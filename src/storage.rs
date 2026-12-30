use crate::model::{Event, Library, MAX_EVENTS, NAME_LIMIT, Timeline, parse_date};
use pulse_ui::egui::Context;
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
    thread,
};

const MAX_FILE: u64 = 8 * 1024 * 1024;

pub struct Task<T> {
    done: mpsc::Receiver<Result<T, String>>,
    cancel: Arc<AtomicBool>,
}

impl<T: Send + 'static> Task<T> {
    pub fn start(
        ctx: &Context,
        job: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (post, done) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let _ = thread::Builder::new()
            .name("Timeline files".into())
            .spawn(move || {
                let _ = post.send(job(&stop));
                ctx.request_repaint();
            });
        Self { done, cancel }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.done.try_recv() {
            Ok(result) => Some(result.map_err(|e| e.chars().take(400).collect())),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("File worker stopped. Please retry.".into()))
            }
        }
    }
}

fn read(file: File, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err("Choose a regular file of up to 8 MiB.".into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let mut source = file.take(MAX_FILE + 1);
    let mut buf = [0; 32 * 1024];
    loop {
        check_cancel(cancel)?;
        let n = source.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    if bytes.len() as u64 > MAX_FILE {
        return Err("File exceeds 8 MiB.".into());
    }
    Ok(bytes)
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Canceled".into())
    } else {
        Ok(())
    }
}

fn decode_json(bytes: &[u8]) -> Result<Library, String> {
    let mut library: Library =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .map_err(|e| format!("Not a Timeline JSON file: {e}"))?;
    library.validate()?;
    for timeline in &mut library.timelines {
        Arc::make_mut(timeline).sort();
    }
    Ok(library)
}

pub fn load(path: &Path, cancel: &AtomicBool) -> Result<Library, String> {
    if path
        .with_added_extension("pending")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Err("An interrupted save remains. Move timelines.json.pending to a safe location before retrying. You can rename the copy to .json and review it using Import.".into());
    }
    match File::open(path) {
        Ok(file) => decode_json(&read(file, cancel)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Library::new()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn save(path: &Path, library: &Library) -> Result<(), String> {
    let data = serde_json::to_vec(library).map_err(|e| e.to_string())?;
    pulse_ui::save(path, data).map_err(|e| e.to_string())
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

fn decode_csv(bytes: &[u8], name: &str, cancel: &AtomicBool) -> Result<Library, String> {
    let mut reader = csv::Reader::from_reader(bytes);
    let mut events = Vec::new();
    for (index, row) in reader.deserialize::<CsvRow>().enumerate() {
        check_cancel(cancel)?;
        if index >= MAX_EVENTS {
            return Err(format!("CSV exceeds {MAX_EVENTS} events."));
        }
        let at = |e: String| format!("CSV record {}: {e}", index + 2);
        let row = row.map_err(|e| at(e.to_string()))?;
        let event = Event {
            title: row.title,
            start: parse_date(&row.start).map_err(at)?,
            end: if row.end.trim().is_empty() {
                None
            } else {
                Some(parse_date(&row.end).map_err(at)?)
            },
            lane: if row.lane.trim().is_empty() {
                "General".into()
            } else {
                row.lane
            },
            notes: row.notes,
        };
        event.validate().map_err(at)?;
        events.push(Arc::new(event));
    }
    if events.is_empty() {
        return Err("The CSV has no events. Include a title,start,end,lane,notes header and at least one record.".into());
    }
    let mut timeline = Timeline {
        name: name.chars().take(NAME_LIMIT).collect(),
        events,
    };
    timeline.sort();
    let library = Library::single(Arc::new(timeline));
    library.validate()?;
    Ok(library)
}

pub fn import(path: &Path, cancel: &AtomicBool) -> Result<Library, String> {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if !matches!(ext.as_str(), "csv" | "json") {
        return Err("Choose a Rusty Timeline JSON file or a UTF-8 CSV.".into());
    }
    let bytes = read(File::open(path).map_err(|e| e.to_string())?, cancel)?;
    let library = if ext == "csv" {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Imported");
        decode_csv(&bytes, name, cancel)?
    } else {
        decode_json(&bytes)?
    };
    check_cancel(cancel)?;
    if library.timelines.is_empty() {
        return Err("No timelines were found in the file.".into());
    }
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

fn encode_csv(timeline: &Timeline) -> Result<Vec<u8>, String> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    writer
        .write_record(["title", "start", "end", "lane", "notes"])
        .map_err(|e| e.to_string())?;
    for event in &timeline.events {
        writer
            .write_record([
                safe_cell(&event.title),
                event.start.to_string(),
                event.end.map(|d| d.to_string()).unwrap_or_default(),
                safe_cell(&event.lane),
                safe_cell(&event.notes),
            ])
            .map_err(|e| e.to_string())?;
    }
    writer.into_inner().map_err(|e| e.to_string())
}

pub fn export(
    path: &Path,
    library: &Library,
    csv: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let extension = if csv { "csv" } else { "json" };
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
        return Err(format!("Choose a file ending in .{extension}."));
    }
    let bytes = if csv {
        encode_csv(library.current().ok_or("No timeline selected.")?)?
    } else {
        serde_json::to_vec(library).map_err(|e| e.to_string())?
    };
    check_cancel(cancel)?;
    let mut dest = File::create_new(path).map_err(|e| match e.kind() {
        io::ErrorKind::AlreadyExists => {
            "That file already exists. Choose a new name to keep both copies.".into()
        }
        _ => e.to_string(),
    })?;
    let result = (|| {
        for chunk in bytes.chunks(32 * 1024) {
            check_cancel(cancel)?;
            dest.write_all(chunk).map_err(|e| e.to_string())?;
        }
        dest.sync_all().map_err(|e| e.to_string())
    })();
    if result.is_err() {
        drop(dest);
        if let Err(e) = fs::remove_file(path) {
            return Err(format!(
                "Export stopped. Could not remove the incomplete file: {e}"
            ));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(data: &[u8]) -> Result<Library, String> {
        decode_csv(data, "Project", &AtomicBool::new(false))
    }

    #[test]
    fn multiline_csv_to_sorted_json_and_back() {
        let input = b"\xef\xbb\xbftitle,start,end,lane,notes\r\nFinish,2024-08-31,,Team,\r\n\"Plan, phase 1\",2024-07-01,2024-08-02,,\"A \"\"quote\"\"\nnext\"\r\n";
        let library = csv(input).unwrap();
        let events = &library.current().unwrap().events;
        assert_eq!(events[0].lane, "General");
        assert_eq!(events[0].notes, "A \"quote\"\nnext");
        assert_eq!(events[1].title, "Finish");
        let json = serde_json::to_vec(&library).unwrap();
        assert_eq!(decode_json(&json).unwrap(), library);
        assert_eq!(
            csv(&encode_csv(library.current().unwrap()).unwrap()).unwrap(),
            library
        );
    }

    #[test]
    fn bad_record_or_unsupported_document_rejects_the_whole_import() {
        assert!(
            csv(b"title,start\nA,2020-01-01\nB,2021-02-29")
                .unwrap_err()
                .contains("record 3")
        );
        assert!(csv(b"title,start,unknown\nA,2024-01-01,X").is_err());
        assert!(csv(b"title,start,end\nBad,2024-06-01,2024-05-31").is_err());
        assert!(decode_json(br#"{"version":2,"active":null,"timelines":[]}"#).is_err());
        assert!(decode_json(br#"{"version":1,"active":0,"timelines":[]}"#).is_err());
        assert!(decode_csv(b"title,start\nA,2024-01-01", "X", &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn spreadsheet_export_guards_every_free_text_column() {
        let library = csv(b"title,start,lane,notes\n=1+1,2024-02-01,+name, @note").unwrap();
        let bytes = encode_csv(library.current().unwrap()).unwrap();
        let safe = csv(&bytes).unwrap();
        let event = &safe.current().unwrap().events[0];
        assert_eq!(event.title, "'=1+1");
        assert_eq!(event.lane, "'+name");
        assert_eq!(event.notes, "' @note");
        assert_eq!(library.current().unwrap().events[0].title, "=1+1");
    }
}
