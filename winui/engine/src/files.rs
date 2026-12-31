use anyhow::{Context, Result, ensure};
use rusty_timeline_engine::model::{Event, Library, MAX_EVENTS, NAME_LIMIT, Timeline, parse_date};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_FILE: u64 = 8 * 1024 * 1024;
const BLOCK: usize = 32 * 1024;

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::new(ErrorKind::Interrupted, "File transfer cancelled").into());
    }
    Ok(())
}

fn read_file(file: File, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= MAX_FILE,
        "Choose a regular file of up to 8 MiB"
    );
    let mut bytes = Vec::with_capacity(info.len() as usize);
    let mut file = file.take(MAX_FILE + 1);
    let mut block = [0; BLOCK];
    loop {
        check(cancel)?;
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&block[..n]);
    }
    ensure!(bytes.len() as u64 <= MAX_FILE, "File exceeds 8 MiB");
    Ok(bytes)
}

fn read_profile(path: &Path) -> Result<Option<Vec<u8>>> {
    ensure!(
        !path.with_added_extension("pending").try_exists()?,
        "An interrupted save remains. Move timelines.json.pending to a safe location before retrying. Rename the copy to .json to review it with Import"
    );
    match path.symlink_metadata() {
        Ok(info) => {
            ensure!(
                info.is_file(),
                "The library must be a regular file, not a link"
            );
            Ok(Some(read_file(File::open(path)?, &AtomicBool::default())?))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn write_new(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<()> {
    ensure!(bytes.len() as u64 <= MAX_FILE, "Output would exceed 8 MiB");
    check(cancel)?;
    let mut file = File::create_new(path).context("Use a new filename in a writable folder")?;
    let written: Result<()> = (|| {
        for block in bytes.chunks(BLOCK) {
            check(cancel)?;
            file.write_all(block)?;
        }
        check(cancel)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = written {
        drop(file);
        fs::remove_file(path).context("Could not remove the incomplete file")?;
        return Err(error).context("Could not finish writing the file");
    }
    Ok(())
}

fn decode_json(bytes: &[u8]) -> Result<Library> {
    let mut library: Library =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .context("Not a Timeline JSON file")?;
    library.validate().map_err(anyhow::Error::msg)?;
    for timeline in &mut library.timelines {
        Arc::make_mut(timeline).sort();
    }
    Ok(library)
}

pub struct Profile {
    pub(super) path: PathBuf,
    saved: Option<Vec<u8>>,
}

impl Profile {
    pub fn require_separate_copy(&self, path: &Path) -> Result<()> {
        if let Some((name, active)) = path.file_name().zip(self.path.file_name())
            && name.eq_ignore_ascii_case(active)
        {
            let parent = path.parent().context("Choose a file")?.canonicalize()?;
            let profile = self
                .path
                .parent()
                .context("Missing library folder")?
                .canonicalize()?;
            ensure!(
                !parent.as_os_str().eq_ignore_ascii_case(profile.as_os_str()),
                "Choose a separate file, not the active Timeline library"
            );
        }
        Ok(())
    }

    pub fn load(path: PathBuf) -> Result<(Self, Library)> {
        let saved = read_profile(&path)?;
        let library = saved
            .as_deref()
            .map(decode_json)
            .transpose()
            .context("Cannot read the library. No data has been replaced")?
            .unwrap_or_default();
        Ok((Self { path, saved }, library))
    }

    pub fn save(&mut self, library: &Library) -> Result<()> {
        let bytes = serde_json::to_vec(library)?;
        let lock = File::options()
            .write(true)
            .read(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_added_extension("lock"))?;
        lock.try_lock()
            .context("Another window is saving. Retry the save")?;
        ensure!(
            read_profile(&self.path)? == self.saved,
            "This library changed in another window. Make a JSON backup before reloading"
        );
        let pending = self.path.with_added_extension("pending");
        write_new(&pending, &bytes, &AtomicBool::default())?;
        if let Err(error) = fs::rename(&pending, &self.path) {
            let _ = fs::remove_file(pending);
            return Err(error).context("Cannot finish saving the library");
        }
        self.saved = Some(bytes);
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CsvRow {
    title: String,
    start: String,
    #[serde(default)]
    end: String,
    #[serde(default)]
    lane: String,
    #[serde(default)]
    notes: String,
}

impl CsvRow {
    fn event(self) -> Result<Event> {
        let event = Event {
            title: self.title,
            start: parse_date(&self.start).map_err(anyhow::Error::msg)?,
            end: (!self.end.trim().is_empty())
                .then(|| parse_date(&self.end))
                .transpose()
                .map_err(anyhow::Error::msg)?,
            lane: if self.lane.trim().is_empty() {
                "General".into()
            } else {
                self.lane
            },
            notes: self.notes,
        };
        event.validate().map_err(anyhow::Error::msg)?;
        Ok(event)
    }
}

fn has_extension(path: &Path, name: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(name))
}

pub fn import(path: &Path, cancel: &AtomicBool) -> Result<Library> {
    let csv = has_extension(path, "csv");
    ensure!(
        csv || has_extension(path, "json"),
        "Choose a Timeline JSON file or a UTF-8 CSV"
    );
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Choose a regular file, not a folder or link"
    );
    let bytes = read_file(File::open(path)?, cancel)?;
    if !csv {
        let library = decode_json(&bytes)?;
        check(cancel)?;
        ensure!(!library.timelines.is_empty(), "No timelines in this backup");
        return Ok(library);
    }
    let mut reader = csv::Reader::from_reader(bytes.as_slice());
    let mut events = Vec::new();
    for (index, row) in reader.deserialize::<CsvRow>().enumerate() {
        check(cancel)?;
        ensure!(index < MAX_EVENTS, "CSV exceeds {MAX_EVENTS} events");
        let row = row
            .map_err(anyhow::Error::from)
            .and_then(CsvRow::event)
            .with_context(|| format!("CSV record {}", index + 2))?;
        events.push(Arc::new(row));
    }
    ensure!(
        !events.is_empty(),
        "Include a header and at least one event"
    );
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported");
    let mut timeline = Timeline {
        name: name.chars().take(NAME_LIMIT).collect(),
        events,
    };
    timeline.sort();
    let library = Library::single(Arc::new(timeline));
    library.validate().map_err(anyhow::Error::msg)?;
    Ok(library)
}

fn safe_cell(value: &str) -> String {
    if value
        .trim_start()
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
        || value.starts_with(['\t', '\r', '\n'])
    {
        format!("'{value}")
    } else {
        value.into()
    }
}

pub fn export(path: &Path, library: &Library, format: &str, cancel: &AtomicBool) -> Result<()> {
    check(cancel)?;
    let csv = format == "csv";
    let ext = if csv { "csv" } else { "json" };
    ensure!(has_extension(path, ext), "Choose a .{ext} filename");
    let current = || library.current().context("Choose a timeline first");
    let bytes = match format {
        "backup" => serde_json::to_vec(library)?,
        "json" => serde_json::to_vec(&Library::single(current()?.clone()))?,
        "csv" => {
            let timeline = current()?;
            ensure!(
                !timeline.events.is_empty(),
                "Add an event before exporting CSV"
            );
            let mut writer = csv::Writer::from_writer(Vec::new());
            writer.write_record(["title", "start", "end", "lane", "notes"])?;
            for event in &timeline.events {
                check(cancel)?;
                writer.write_record([
                    safe_cell(&event.title),
                    event.start.to_string(),
                    event.end.map(|d| d.to_string()).unwrap_or_default(),
                    safe_cell(&event.lane),
                    safe_cell(&event.notes),
                ])?;
            }
            writer.into_inner()?
        }
        _ => anyhow::bail!("Choose a backup or timeline export format"),
    };
    write_new(path, &bytes, cancel)
}
