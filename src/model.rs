use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};

pub const NAME_LIMIT: usize = 64;
pub const TITLE_LIMIT: usize = 120;
pub const LANE_LIMIT: usize = 36;
pub const NOTE_LIMIT: usize = 2400;
pub const MAX_EVENTS: usize = 5000;
const MAX_TIMELINES: usize = 64;
const HISTORY: usize = 32;

pub fn parse_date(value: &str) -> Result<NaiveDate, String> {
    let value = value.trim();
    if let Ok(date) = value.parse::<NaiveDate>()
        && (1..=9999).contains(&date.year())
        && date.to_string() == value
    {
        return Ok(date);
    }
    Err("Use a valid YYYY-MM-DD date, from year 0001 to 9999.".into())
}

fn check_line(value: &str, name: &str, max: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("Enter a {name}."));
    }
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(format!(
            "Use a single line of up to {max} characters for the {name}."
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub title: String,
    pub start: NaiveDate,
    pub end: Option<NaiveDate>,
    pub lane: String,
    pub notes: String,
}

impl Event {
    pub fn last(&self) -> NaiveDate {
        self.end.unwrap_or(self.start)
    }

    pub fn dates(&self) -> String {
        match self.end {
            Some(end) => format!("{} – {end}", self.start),
            None => self.start.to_string(),
        }
    }

    pub fn duration(&self) -> String {
        match self.end {
            Some(end) => {
                let days = (end - self.start).num_days() + 1;
                if days == 1 {
                    "1 day".into()
                } else {
                    format!("{days} days")
                }
            }
            None => "Milestone".into(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        check_line(&self.title, "title", TITLE_LIMIT)?;
        check_line(&self.lane, "lane name", LANE_LIMIT)?;
        if self.notes.chars().count() > NOTE_LIMIT
            || self
                .notes
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        {
            return Err(format!(
                "Notes may contain up to {NOTE_LIMIT} characters of plain text."
            ));
        }
        if !(1..=9999).contains(&self.start.year()) || !(1..=9999).contains(&self.last().year()) {
            return Err("Dates must fall between years 0001 and 9999.".into());
        }
        if self.last() < self.start {
            return Err("The end date cannot be earlier than the start date.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    pub name: String,
    pub events: Vec<Arc<Event>>,
}

impl Timeline {
    pub fn lanes(&self) -> BTreeSet<&str> {
        self.events.iter().map(|e| e.lane.as_str()).collect()
    }

    pub fn range(&self) -> Option<(NaiveDate, NaiveDate)> {
        let first = self.events.first()?.start;
        Some((first, self.events.iter().map(|e| e.last()).max()?))
    }

    pub fn sort(&mut self) {
        self.events.sort_by_key(|e| (e.start, e.last()));
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    pub version: u32,
    pub active: Option<usize>,
    pub timelines: Vec<Arc<Timeline>>,
}

impl Library {
    pub fn new() -> Self {
        Self {
            version: 1,
            active: None,
            timelines: vec![],
        }
    }

    pub fn single(timeline: Arc<Timeline>) -> Self {
        Self {
            active: Some(0),
            timelines: vec![timeline],
            ..Self::new()
        }
    }

    pub fn current(&self) -> Option<&Arc<Timeline>> {
        self.active.map(|i| &self.timelines[i])
    }

    pub fn count(&self) -> usize {
        self.timelines.iter().map(|t| t.events.len()).sum()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("Unrecognized library version. Check for a newer release.".into());
        }
        if self.active.is_none() != self.timelines.is_empty()
            || self
                .active
                .is_some_and(|index| index >= self.timelines.len())
        {
            return Err("The active timeline is missing from the library.".into());
        }
        if self.timelines.len() > MAX_TIMELINES || self.count() > MAX_EVENTS {
            return Err(format!(
                "A library holds up to {MAX_TIMELINES} timelines and {MAX_EVENTS} events in total."
            ));
        }
        let mut names = BTreeSet::new();
        let mut text_bytes = 0;
        for timeline in &self.timelines {
            check_line(&timeline.name, "timeline name", NAME_LIMIT)?;
            if !names.insert(timeline.name.trim().to_lowercase()) {
                return Err("That timeline name is already in use.".into());
            }
            for (i, event) in timeline.events.iter().enumerate() {
                event
                    .validate()
                    .map_err(|e| format!("{} • Event {}: {e}", timeline.name, i + 1))?;
                text_bytes += event.title.len() + event.lane.len() + event.notes.len();
            }
        }
        // Leave room for escaped characters and field names in the 8 MiB file limit.
        if text_bytes > 3 * 1024 * 1024 {
            return Err("The library has reached its 3 MiB text budget. Export a timeline before removing it.".into());
        }
        Ok(())
    }

    pub fn unique_name(&self, name: &str) -> String {
        for n in 1..=self.timelines.len() + 1 {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!(" ({n})")
            };
            let mut candidate = name
                .trim()
                .chars()
                .take(NAME_LIMIT - suffix.len())
                .collect::<String>();
            candidate.push_str(&suffix);
            if !self
                .timelines
                .iter()
                .any(|t| t.name.trim().to_lowercase() == candidate.to_lowercase())
            {
                return candidate;
            }
        }
        unreachable!()
    }

    fn edit(&mut self, edit: Edit) -> Result<Option<usize>, String> {
        let mut selected = None;
        match edit {
            Edit::New(name) => {
                self.active = Some(self.timelines.len());
                self.timelines.push(Arc::new(Timeline {
                    name,
                    events: vec![],
                }));
            }
            Edit::Rename(index, name) => Arc::make_mut(&mut self.timelines[index]).name = name,
            Edit::Remove(index) => {
                self.timelines.remove(index);
                self.active = self.active.and_then(|active| {
                    let new = if active > index { active - 1 } else { active };
                    self.timelines
                        .len()
                        .checked_sub(1)
                        .map(|last| new.min(last))
                });
            }
            Edit::Import(timelines) => {
                self.active = Some(self.timelines.len());
                for mut timeline in timelines {
                    Arc::make_mut(&mut timeline).name = self.unique_name(&timeline.name);
                    self.timelines.push(timeline);
                }
            }
            Edit::Put(index, event) => {
                event.validate()?;
                let events = self.events_mut();
                if let Some(i) = index {
                    events.remove(i);
                }
                let at =
                    events.partition_point(|e| (e.start, e.last()) <= (event.start, event.last()));
                events.insert(at, Arc::new(event));
                selected = Some(at);
            }
            Edit::Delete(i) => {
                self.events_mut().remove(i);
            }
            Edit::Lane(from, to) => {
                check_line(&to, "lane name", LANE_LIMIT)?;
                for event in self.events_mut().iter_mut().filter(|e| e.lane == from) {
                    Arc::make_mut(event).lane.clone_from(&to);
                }
            }
        }
        self.validate()?;
        Ok(selected)
    }

    fn events_mut(&mut self) -> &mut Vec<Arc<Event>> {
        let index = self.active.expect("event edits require an open timeline");
        &mut Arc::make_mut(&mut self.timelines[index]).events
    }
}

pub enum Edit {
    New(String),
    Rename(usize, String),
    Remove(usize),
    Import(Vec<Arc<Timeline>>),
    Put(Option<usize>, Event),
    Delete(usize),
    Lane(String, String),
}

pub struct History {
    pub live: Library,
    past: VecDeque<Library>,
    future: Vec<Library>,
}

impl History {
    pub fn new(live: Library) -> Self {
        Self {
            live,
            past: VecDeque::new(),
            future: vec![],
        }
    }

    pub fn apply(&mut self, edit: Edit) -> Result<Option<usize>, String> {
        // Snapshots share untouched timelines and events. Invalid edits never replace live data.
        let mut next = self.live.clone();
        let selected = next.edit(edit)?;
        self.past.push_back(std::mem::replace(&mut self.live, next));
        if self.past.len() > HISTORY {
            self.past.pop_front();
        }
        self.future.clear();
        Ok(selected)
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn travel(&mut self, redo: bool) -> bool {
        if redo {
            if let Some(next) = self.future.pop() {
                self.past.push_back(std::mem::replace(&mut self.live, next));
                return true;
            }
        } else if let Some(previous) = self.past.pop_back() {
            self.future
                .push(std::mem::replace(&mut self.live, previous));
            return true;
        }
        false
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    All,
    Milestones,
    Spans,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All types",
            Self::Milestones => "Milestones",
            Self::Spans => "Spans",
        }
    }
}

#[derive(Default, PartialEq, Clone)]
pub struct Filters {
    pub query: String,
    pub lane: Option<String>,
    pub kind: Kind,
}

impl Filters {
    pub fn matching(&self, timeline: &Timeline) -> Vec<usize> {
        let mut search = pulse_ui::TextFilter::new(self.query.trim());
        timeline
            .events
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                if self.lane.as_ref().is_some_and(|lane| *lane != e.lane)
                    || (self.kind == Kind::Milestones && e.end.is_some())
                    || (self.kind == Kind::Spans && e.end.is_none())
                {
                    return None;
                }
                (search.matches(&e.title)
                    || search.matches(&e.lane)
                    || search.matches(&e.notes)
                    || search.matches(&e.dates()))
                .then_some(i)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(title: &str, date: &str) -> Event {
        Event {
            title: title.into(),
            start: parse_date(date).unwrap(),
            end: None,
            lane: "Work".into(),
            notes: "Résumé".into(),
        }
    }

    #[test]
    fn dates_and_selection_survive_edit_delete_and_history_branch() {
        let mut h = History::new(Library::new());
        h.apply(Edit::New("History".into())).unwrap();
        h.apply(Edit::Put(None, event("One", "2024-02-29")))
            .unwrap();
        let mut earlier = event("Two", "2024-02-28");
        earlier.end = Some(parse_date("2024-03-01").unwrap());
        assert_eq!(earlier.duration(), "3 days");
        assert_eq!(h.apply(Edit::Put(None, earlier)).unwrap(), Some(0));
        assert_eq!(
            h.apply(Edit::Put(Some(0), event("Three", "2025-03-01")))
                .unwrap(),
            Some(1)
        );
        h.apply(Edit::Delete(1)).unwrap();
        assert_eq!(h.live.current().unwrap().events[0].title, "One");
        assert!(h.travel(false));
        assert_eq!(h.live.current().unwrap().events[1].title, "Three");
        assert!(h.travel(true));
        assert!(h.travel(false));
        h.apply(Edit::Lane("Work".into(), "Career".into())).unwrap();
        assert!(!h.travel(true));
        assert!(
            h.live
                .current()
                .unwrap()
                .events
                .iter()
                .all(|e| e.lane == "Career")
        );
    }

    #[test]
    fn invalid_edits_leave_original_and_redo_intact() {
        let mut h = History::new(Library::new());
        h.apply(Edit::New("Record".into())).unwrap();
        h.apply(Edit::Put(None, event("Valid", "2020-05-02")))
            .unwrap();
        h.apply(Edit::Remove(0)).unwrap();
        assert!(h.travel(false));
        let original = h.live.clone();
        let mut bad = event("Impossible", "2020-05-02");
        bad.end = Some(parse_date("2020-05-01").unwrap());
        assert!(h.apply(Edit::Put(Some(0), bad)).is_err());
        assert!(h.apply(Edit::New("record".into())).is_err());
        assert!(parse_date("2023-02-29").is_err());
        assert!(parse_date("0000-01-01").is_err());
        assert_eq!(h.live, original);
        assert!(h.travel(true));
        assert!(h.live.current().is_none());
    }

    #[test]
    fn imported_names_and_combined_filters_do_not_mix_timelines() {
        let mut h = History::new(Library::new());
        h.apply(Edit::New("A".into())).unwrap();
        let milestone = event("Visit", "2001-01-01");
        let mut span = event("Study", "2002-01-01");
        span.end = Some(parse_date("2003-01-01").unwrap());
        let imported = Arc::new(Timeline {
            name: "A".into(),
            events: vec![Arc::new(milestone), Arc::new(span)],
        });
        h.apply(Edit::Import(vec![imported.clone(), imported]))
            .unwrap();
        let timeline = h.live.current().unwrap();
        assert_eq!(timeline.name, "A (2)");
        assert_eq!(h.live.timelines[2].name, "A (3)");
        let mut filter = Filters {
            kind: Kind::Spans,
            lane: Some("Work".into()),
            query: "RÉSUMÉ".into(),
        };
        assert_eq!(filter.matching(timeline), [1]);
        filter.lane = None;
        filter.query = "2003".into();
        assert_eq!(filter.matching(timeline), [1]);
        h.apply(Edit::Remove(0)).unwrap();
        assert_eq!(h.live.current().unwrap().name, "A (2)");
        assert!(h.travel(false));
        assert!(h.travel(false));
        assert_eq!(h.live.current().unwrap().name, "A");
    }
}
