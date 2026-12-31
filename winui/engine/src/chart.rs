use anyhow::{Context, Result, ensure};
use chrono::{Datelike, NaiveDate};
use rusty_timeline_engine::model::{Filters, Kind, Timeline};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

const LAST: i32 = 3_652_059;

#[derive(Serialize)]
struct Bar {
    index: usize,
    left: f64,
    width: f64,
    start: f64,
    end: f64,
}

#[derive(Serialize)]
struct Track<'a> {
    lane: &'a str,
    count: usize,
    color: usize,
    bars: Vec<Bar>,
}

fn centered(middle: i32, days: i32) -> (i32, i32) {
    let days = days.clamp(7, LAST);
    let start = middle.clamp(1, LAST) - (days - 1) / 2;
    (start.clamp(1, LAST - days + 1), days)
}

fn fit(timeline: &Timeline, matches: &[usize]) -> (i32, i32) {
    let Some(&first) = matches.first() else {
        return (1, 14);
    };
    let start = timeline.events[first].start.num_days_from_ce();
    let end = matches
        .iter()
        .map(|&i| timeline.events[i].last().num_days_from_ce())
        .max()
        .unwrap_or(start);
    centered((start + end) / 2, ((end - start + 1) * 6 / 5).max(14))
}

fn window(extent: (i32, i32), request: &Value) -> Result<(i32, i32)> {
    if request["center"].is_null() {
        return Ok(extent);
    }
    let (first, days) = centered(
        serde_json::from_value(request["center"].clone()).context("Choose a calendar day")?,
        serde_json::from_value(request["days"].clone()).context("Choose a scale")?,
    );
    let motion = &request["motion"];
    if motion.is_null() {
        return Ok((first, days));
    }
    let fraction = motion["fraction"].as_f64().context("Choose a position")?;
    let (start, length) = match motion["kind"].as_str() {
        Some("pan") => (
            f64::from(first) + f64::from(days) * fraction.clamp(-1., 1.),
            days,
        ),
        Some("zoom") => {
            let factor = motion["factor"]
                .as_f64()
                .filter(|f| *f > 0.)
                .context("Choose a zoom factor")?;
            let length = (f64::from(days) * factor)
                .round()
                .clamp(7., f64::from(LAST)) as i32;
            // Keep the date at the pointer fixed, except when a calendar edge intervenes.
            (
                f64::from(first) + f64::from(days - length) * fraction.clamp(0., 1.),
                length,
            )
        }
        Some("overview") => {
            let day = extent.0 + (f64::from(extent.1 - 1) * fraction.clamp(0., 1.)).round() as i32;
            return Ok(centered(day, days));
        }
        _ => anyhow::bail!("Choose pan, zoom or overview"),
    };
    Ok(((start.round() as i32).clamp(1, LAST - length + 1), length))
}

fn ticks(first: i32, days: i32, width: f64) -> Vec<Value> {
    let minimum = f64::from(days) * 95.0 / width;
    let stop = first + days;
    let mut ticks = vec![];
    let date = |day| NaiveDate::from_num_days_from_ce_opt(day).expect("day in calendar");
    let tick = |day: NaiveDate, format: &str| {
        let x = width * (f64::from(day.num_days_from_ce() - first) + 0.5) / f64::from(days);
        json!({"date":day,"label":day.format(format).to_string(),"x":x})
    };
    if let Some(step) = [1, 2, 4, 7, 14]
        .into_iter()
        .find(|&step| f64::from(step) >= minimum)
    {
        let mut day = (first - 1 + step - 1) / step * step + 1;
        while day < stop {
            ticks.push(tick(date(day), "%d %b"));
            day += step;
        }
    } else {
        let step = [
            1, 2, 3, 6, 12, 24, 60, 120, 240, 600, 1200, 2400, 6000, 12000, 24000,
        ]
        .into_iter()
        .find(|&months| f64::from(months) * 30. >= minimum)
        .unwrap_or(60000);
        let start = date(first);
        let month = start.year() * 12 + start.month0() as i32;
        let mut current = (month + step - 1) / step * step;
        while current / 12 <= 9999 {
            let day = NaiveDate::from_ymd_opt(current / 12, (current % 12) as u32 + 1, 1)
                .expect("first day of a calendar month");
            if day.num_days_from_ce() >= stop {
                break;
            }
            if day.num_days_from_ce() >= first {
                ticks.push(tick(day, if step >= 12 { "%Y" } else { "%b %Y" }));
            }
            current += step;
        }
    }
    if ticks.is_empty() {
        ticks.push(tick(date(first + days / 2), "%b %Y"));
    }
    ticks
}

fn layout<'a>(
    timeline: &'a Timeline,
    matches: &[usize],
    first: i32,
    days: i32,
    width: f64,
) -> Vec<Track<'a>> {
    let project = |day: i32| width * f64::from(day - first) / f64::from(days);
    let mut lanes: BTreeMap<_, _> = timeline
        .lanes()
        .into_iter()
        .enumerate()
        .map(|(color, name)| (name, (color, 0_usize, Vec::<Bar>::new())))
        .collect();
    for &index in matches {
        let event = &timeline.events[index];
        let (_, count, bars) = lanes.get_mut(event.lane.as_str()).expect("event lane");
        *count += 1;
        let start = event.start.num_days_from_ce();
        let end = event.last().num_days_from_ce();
        if start >= first + days || end < first {
            continue;
        }
        let (start, end) = if event.end.is_none() {
            let point = (project(start) + project(start + 1)) / 2.0;
            (point, point)
        } else {
            (project(start).max(0.0), project(end + 1).min(width))
        };
        let label = (event.title.chars().count() as f64 * 8.0 + 30.0).clamp(86.0, 230.0);
        let bar_width = (end - start).max(label).min(width);
        let left =
            (start - if event.end.is_none() { 12.0 } else { 0.0 }).clamp(0.0, width - bar_width);
        bars.push(Bar {
            index,
            left,
            width: bar_width,
            start,
            end,
        });
    }
    let mut tracks: Vec<Track<'_>> = vec![];
    for (lane, (color, count, mut bars)) in lanes {
        if count == 0 {
            continue;
        }
        if bars.is_empty() {
            tracks.push(Track {
                lane,
                count,
                color,
                bars,
            });
            continue;
        }
        // Stack labels as well as endpoints. Reuse the first free row within each lane.
        bars.sort_by(|a, b| a.left.total_cmp(&b.left));
        let mut rows = BinaryHeap::<Reverse<(i32, usize)>>::new();
        for bar in bars {
            let row = if rows
                .peek()
                .is_some_and(|Reverse((end, _))| f64::from(*end) + 5.0 <= bar.left)
            {
                let Reverse((_, row)) = rows.pop().expect("a free track is available");
                row
            } else {
                tracks.push(Track {
                    lane,
                    count,
                    color,
                    bars: Vec::new(),
                });
                tracks.len() - 1
            };
            rows.push(Reverse(((bar.left + bar.width).ceil() as i32, row)));
            tracks[row].bars.push(bar);
        }
    }
    tracks
}

pub fn render(timeline: &Timeline, request: &Value) -> Result<Value> {
    let filters = Filters {
        query: request["query"].as_str().unwrap_or_default().to_owned(),
        lane: serde_json::from_value(request["lane"].clone())?,
        kind: match request["kind"].as_u64().unwrap_or_default() {
            0 => Kind::All,
            1 => Kind::Milestones,
            2 => Kind::Spans,
            _ => anyhow::bail!("Choose milestones, spans or both"),
        },
    };
    let focus: Option<usize> = serde_json::from_value(request["focus"].clone())?;
    if focus.is_none()
        && let Some(name) = &filters.lane
    {
        ensure!(timeline.lanes().contains(name.as_str()), "Choose a lane");
    }
    let mut matches = filters.matching(timeline);
    let cleared = focus.is_some_and(|id| !matches.contains(&id));
    if cleared {
        matches = (0..timeline.events.len()).collect();
    }
    let width = request["width"]
        .as_f64()
        .unwrap_or(640.0)
        .clamp(280., 4096.);
    let extent = fit(timeline, &matches);
    let (first, days) = if let Some(index) = focus {
        let event = timeline
            .events
            .get(index)
            .context("Choose an existing event")?;
        let start = event.start.num_days_from_ce();
        let end = event.last().num_days_from_ce();
        let needed = ((end - start + 1) * 115 + 99) / 100;
        let days: Option<i32> = serde_json::from_value(request["days"].clone())?;
        centered((start + end) / 2, needed.max(days.unwrap_or(90)))
    } else {
        window(extent, request)?
    };
    let tracks = layout(timeline, &matches, first, days, width);
    let ticks = ticks(first, days, width);
    let mut bins = vec![0_u32; (width / 4.) as usize];
    for &index in &matches {
        let day = timeline.events[index].start.num_days_from_ce();
        let bin = (day - extent.0) as usize * bins.len() / extent.1 as usize;
        bins[bin] += 1;
    }
    let in_view: usize = tracks.iter().map(|t| t.bars.len()).sum();
    let earliest = matches.first().map(|&index| timeline.events[index].start);
    let latest = matches
        .iter()
        .map(|&index| timeline.events[index].last())
        .max();
    Ok(
        json!({"matches":matches,"first":first,"center":first+(days-1)/2,
        "days":days, "tracks":tracks, "width":width, "ticks":ticks, "visible":in_view,"cleared":cleared,
        "overview":{"first":extent.0,"days":extent.1,"bins":bins,"earliest":earliest,"latest":latest}}),
    )
}
