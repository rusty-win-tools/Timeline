use anyhow::{Context, Result, bail, ensure};
use chrono::Datelike;
use rusty_timeline_engine::model::{Edit, Event, History, Timeline, parse_date};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

#[path = "chart.rs"]
mod chart;
#[path = "files.rs"]
mod files;
#[path = "transfer.rs"]
mod transfer;

struct Review {
    path: PathBuf,
    timelines: Vec<Arc<Timeline>>,
}

struct Session {
    profile: files::Profile,
    history: History,
    issue: Option<String>,
    review: Option<Review>,
    transfer: Option<transfer::Transfer>,
    revision: u64,
}

#[derive(Default)]
pub struct Engine {
    session: Option<Session>,
}

fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str> {
    request[key]
        .as_str()
        .with_context(|| format!("Enter {key}"))
}

fn confirm(request: &Value) -> Result<()> {
    ensure!(
        request["confirmed"] == true,
        "Review and confirm this action first"
    );
    Ok(())
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        let op = text(request, "op")?;
        if self.session.is_none() {
            ensure!(op == "state", "Reopen the library before making changes");
            self.session = Some(Session::load(crate::data_dir()?.join("timelines.json"))?);
        }
        self.session
            .as_mut()
            .context("Open the library")?
            .handle(request)
    }
}

impl Session {
    fn load(path: PathBuf) -> Result<Self> {
        let (profile, library) = files::Profile::load(path)?;
        Ok(Self {
            profile,
            history: History::new(library),
            issue: None,
            review: None,
            transfer: None,
            revision: 0,
        })
    }

    fn state(&self, selected: Option<usize>) -> Value {
        let library = &self.history.live;
        let timelines: Vec<_> = library
            .timelines
            .iter()
            .map(|timeline| {
                let range = timeline
                    .range()
                    .map(|(first, last)| format!("{first} – {last}"));
                json!({"name":timeline.name,"count":timeline.events.len(),"range":range,
                "lanes":timeline.lanes().len()})
            })
            .collect();
        let mut state = json!({"revision":self.revision,"issue":self.issue,
            "timelines":timelines,"active":library.active,"count":library.count(),
            "can_undo":self.history.can_undo(),"can_redo":self.history.can_redo(),"selected":selected});
        if let Some(timeline) = library.current() {
            state["lanes"] = json!(timeline.lanes());
            state["events"] = Value::Array(timeline.events.iter().map(|event| {
                json!({"title":event.title,"lane":event.lane,"notes":event.notes,"start":event.start,
                    "end":event.end,"dates":event.dates(),"duration":event.duration(),
                    "first":event.start.num_days_from_ce(),"last":event.last().num_days_from_ce()})
            }).collect());
        }
        if let Some(review) = &self.review {
            state["review"] = json!({"path":review.path,"timelines":review.timelines,
                "count":review.timelines.iter().map(|t| t.events.len()).sum::<usize>()});
        }
        state
    }

    fn current(&self) -> Result<&Timeline> {
        self.history
            .live
            .current()
            .map(Arc::as_ref)
            .context("Choose or create a timeline")
    }

    fn event_index(&self, request: &Value) -> Result<usize> {
        let index = serde_json::from_value(request["index"].clone()).context("Choose an event")?;
        ensure!(
            index < self.current()?.events.len(),
            "Choose an event in the current timeline"
        );
        Ok(index)
    }

    fn timeline_index(&self, request: &Value) -> Result<usize> {
        let index =
            serde_json::from_value(request["index"].clone()).context("Choose a timeline")?;
        ensure!(
            index < self.history.live.timelines.len(),
            "Choose a timeline in this library"
        );
        Ok(index)
    }

    fn edit(&self, op: &str, request: &Value) -> Result<Edit> {
        let name = || text(request, "name").map(|s| s.trim().to_owned());
        Ok(match op {
            "new" => Edit::New(name()?),
            "rename" => Edit::Rename(self.timeline_index(request)?, name()?),
            "duplicate" => Edit::Import(vec![
                self.history.live.timelines[self.timeline_index(request)?].clone(),
            ]),
            "remove" => {
                confirm(request)?;
                Edit::Remove(self.timeline_index(request)?)
            }
            "put" => {
                self.current()?;
                let index = (!request["index"].is_null())
                    .then(|| self.event_index(request))
                    .transpose()?;
                let end = if request["end"].is_null() {
                    None
                } else {
                    Some(
                        parse_date(text(request, "end")?)
                            .map_err(anyhow::Error::msg)
                            .context("End date")?,
                    )
                };
                let lane = text(request, "lane")?.trim();
                let event = Event {
                    title: text(request, "title")?.trim().to_owned(),
                    lane: if lane.is_empty() {
                        "General".into()
                    } else {
                        lane.to_owned()
                    },
                    notes: text(request, "notes")?.to_owned(),
                    start: parse_date(text(request, "start")?)
                        .map_err(anyhow::Error::msg)
                        .context("Start date")?,
                    end,
                };
                Edit::Put(index, event)
            }
            "delete" => {
                confirm(request)?;
                Edit::Delete(self.event_index(request)?)
            }
            "lane" => {
                let from = text(request, "from")?;
                let to = name()?;
                let lanes = self.current()?.lanes();
                ensure!(
                    lanes.contains(from) && from != to,
                    "Choose a lane and enter a different name"
                );
                if lanes.contains(to.as_str()) {
                    confirm(request)?;
                }
                Edit::Lane(from.to_owned(), to)
            }
            "accept" => {
                confirm(request)?;
                let review = self
                    .review
                    .as_ref()
                    .context("Inspect an import before adding it")?;
                Edit::Import(review.timelines.clone())
            }
            _ => bail!("Unknown Timeline command"),
        })
    }

    fn handle(&mut self, request: &Value) -> Result<Value> {
        let op = text(request, "op")?;
        if op == "state" {
            return Ok(self.state(None));
        }
        if op == "cancel_transfer" {
            if request["revision"].as_u64() == Some(self.revision)
                && let Some(transfer) = &self.transfer
            {
                transfer.cancel();
                return Ok(json!(true));
            }
            return Ok(json!(false));
        }
        ensure!(
            request["revision"].as_u64() == Some(self.revision),
            "This timeline changed. Review the current selection first"
        );
        if op == "transfer_status" {
            return self.transfer_status();
        }
        ensure!(
            self.transfer.is_none(),
            "Finish or cancel the current transfer first"
        );
        match op {
            "chart" => return chart::render(self.current()?, request),
            "preview" | "export" => return self.start_transfer(request),
            "reload" => {
                confirm(request)?;
                let mut loaded = Self::load(self.profile.path.clone())?;
                loaded.revision = self.revision + 1;
                *self = loaded;
                return Ok(self.state(None));
            }
            "cancel" => {
                ensure!(self.review.is_some(), "No import pending");
                self.review = None;
                self.revision += 1;
                return Ok(self.state(None));
            }
            _ => {}
        }
        ensure!(
            self.review.is_none() || matches!(op, "accept" | "save"),
            "Finish the pending import in Exchange before changing the library"
        );
        let mut selected = None;
        match op {
            "open" => self.history.live.active = Some(self.timeline_index(request)?),
            "undo" | "redo" => ensure!(
                self.history.travel(op == "redo"),
                "No more edits in this direction"
            ),
            "save" => {}
            _ => {
                selected = self
                    .history
                    .apply(self.edit(op, request)?)
                    .map_err(anyhow::Error::msg)?;
                self.review = None;
            }
        }
        self.revision += 1;
        // Keep a failed autosave available for retry or JSON backup. Do not claim it was persisted.
        self.issue = self
            .profile
            .save(&self.history.live)
            .err()
            .map(|err| format!("{err:#}"));
        Ok(self.state(selected))
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
