use crate::model::{Event, Timeline};
use chrono::{Datelike, NaiveDate};
use pulse_ui::{
    Palette, bold,
    egui::{self, *},
    glyph_button, small,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

const LAST_DAY: f64 = 3_652_059.; // 9999-12-31, day one is 0001-01-01
const ROW: f32 = 38.;
const GUTTER: f32 = 122.;

pub enum Action {
    Jump,
    Select(usize),
    Edit(usize),
    Add(NaiveDate, Option<String>),
}

fn day(date: NaiveDate) -> f64 {
    f64::from(date.num_days_from_ce())
}

fn date(ordinal: f64) -> NaiveDate {
    NaiveDate::from_num_days_from_ce_opt(ordinal.round().clamp(1., LAST_DAY) as i32).unwrap()
}

fn extent(timeline: &Timeline, matches: &[usize]) -> Option<(f64, f64)> {
    let first = day(timeline.events[*matches.first()?].start);
    let last = matches.iter().map(|&i| timeline.events[i].last()).max()?;
    Some((first - 0.5, day(last) + 0.5))
}

pub struct Chart {
    center: f64,
    days: f64,
    reveal: Option<usize>,
}

impl Chart {
    pub fn new(today: NaiveDate) -> Self {
        Self {
            center: day(today),
            days: 90.,
            reveal: None,
        }
    }

    pub fn middle(&self) -> NaiveDate {
        date(self.center)
    }

    fn start(&self) -> f64 {
        self.center - self.days * 0.5
    }

    fn x(&self, value: f64, width: f32) -> f32 {
        ((value - self.start()) / self.days) as f32 * width
    }

    fn at(&self, x: f32, width: f32) -> NaiveDate {
        date(self.start() + self.days * f64::from(x / width))
    }

    fn set(&mut self, center: f64, days: f64) {
        self.days = days.clamp(7., LAST_DAY);
        let margin = self.days * 0.5;
        self.center = center.clamp(0.5 + margin, LAST_DAY + 0.5 - margin);
    }

    pub fn fit(&mut self, timeline: &Timeline, matches: &[usize]) {
        if let Some((first, last)) = extent(timeline, matches) {
            self.set((first + last) * 0.5, ((last - first) * 1.2).max(14.));
        }
        self.reveal = None;
    }

    pub fn focus(&mut self, timeline: &Timeline, index: usize) {
        let event = &timeline.events[index];
        let (a, b) = (day(event.start), day(event.last()));
        self.set((a + b) * 0.5, self.days.max((b - a + 1.) * 1.15));
        self.reveal = Some(index);
    }

    pub fn jump(&mut self, date: NaiveDate) {
        self.set(day(date), self.days);
    }

    pub fn pan(&mut self, fraction: f64) {
        self.set(self.center + self.days * fraction, self.days);
    }

    pub fn zoom(&mut self, factor: f64, pivot: f64) {
        let next = (self.days * factor).clamp(7., LAST_DAY);
        self.set(self.center + (self.days - next) * (pivot - 0.5), next);
    }

    fn ticks(&self, width: f32) -> Vec<(NaiveDate, String)> {
        let minimum = self.days * 102. / f64::from(width);
        let left = self.start();
        let right = left + self.days;
        let mut ticks = Vec::new();
        if let Some(step) = [1, 2, 4, 7, 14]
            .into_iter()
            .find(|&s| f64::from(s) >= minimum)
        {
            let mut number = ((left.ceil() as i32 - 1 + step - 1) / step) * step + 1;
            while f64::from(number) < right {
                let d = date(f64::from(number));
                ticks.push((d, d.format("%d %b").to_string()));
                number += step;
            }
        } else {
            let step = [
                1, 2, 3, 6, 12, 24, 60, 120, 240, 600, 1200, 2400, 6000, 12000, 24000,
            ]
            .into_iter()
            .find(|&months| f64::from(months) * 30. >= minimum)
            .unwrap_or(60000);
            let d = date(left);
            let first = d.year() * 12 + d.month0() as i32;
            let mut month = (first + step - 1) / step * step;
            while month / 12 <= 9999 {
                let boundary =
                    NaiveDate::from_ymd_opt(month / 12, (month % 12) as u32 + 1, 1).unwrap();
                if day(boundary) >= right {
                    break;
                }
                if day(boundary) >= left {
                    let fmt = if step < 12 { "%b %Y" } else { "%Y" };
                    ticks.push((boundary, boundary.format(fmt).to_string()));
                }
                month += step;
            }
        }
        ticks
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        t: Palette,
        timeline: &Timeline,
        matches: &[usize],
        today: NaiveDate,
    ) -> bool {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if glyph_button(ui, "\u{e76b}", "Earlier (Left arrow)").clicked() {
                self.pan(-0.5);
            }
            if glyph_button(ui, "\u{e76c}", "Later (Right arrow)").clicked() {
                self.pan(0.5);
            }
            if glyph_button(ui, "\u{e738}", "Zoom out (−)").clicked() {
                self.zoom(1.8, 0.5);
            }
            let label = if self.days < 730. {
                format!("{:.0} days", self.days)
            } else {
                format!("{:.1} years", self.days / 365.2425)
            };
            ComboBox::from_id_salt("scale")
                .width(120.)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (title, days) in [
                        ("Week", 7.),
                        ("Month", 31.),
                        ("Quarter", 92.),
                        ("Year", 365.25),
                        ("Decade", 3652.5),
                        ("Century", 36525.),
                    ] {
                        if ui
                            .selectable_label((self.days - days).abs() < 0.1, title)
                            .clicked()
                        {
                            self.set(self.center, days);
                        }
                    }
                });
            if glyph_button(ui, "\u{e710}", "Zoom in (+)").clicked() {
                self.zoom(1. / 1.8, 0.5);
            }
            if ui.button("Today").clicked() {
                self.jump(today);
            }
            if ui
                .button("Fit")
                .on_hover_text("Fit all matches (Home)")
                .clicked()
            {
                self.fit(timeline, matches);
            }
            let jump = ui
                .button("Go to…")
                .on_hover_text("Go to date (Ctrl+G)")
                .clicked();
            if ui.available_width() > 185. {
                ui.label(small(t, "Drag to pan • Wheel on ruler"));
            }
            jump
        })
        .inner
    }

    fn drag(&mut self, ui: &Ui, r: &Response, width: f32) {
        if r.dragged() {
            self.pan(-f64::from(ui.input(|i| i.pointer.delta().x) / width));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    fn axis(&mut self, ui: &mut Ui, t: Palette, today: NaiveDate) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 36.), Sense::click_and_drag());
        let plot = plot_rect(rect);
        self.drag(ui, &response, plot.width());
        let hover = response.hover_pos().filter(|p| plot.contains(*p));
        if let Some(pos) = hover {
            let wheel = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            let pivot = f64::from((pos.x - plot.left()) / plot.width());
            if wheel != 0. {
                self.zoom((-f64::from(wheel) * 0.008).exp(), pivot);
            }
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        let p = ui.painter();
        p.rect_filled(rect, 8, t.surface);
        p.text(
            rect.left_center() + vec2(12., 0.),
            Align2::LEFT_CENTER,
            self.middle().format("%b %Y"),
            bold(14.),
            t.accent,
        );
        let axis = p.with_clip_rect(plot);
        for (d, label) in self.ticks(plot.width()) {
            let x = plot.left() + self.x(day(d), plot.width());
            axis.vline(x, plot.y_range(), Stroke::new(1_f32, t.line));
            axis.text(
                pos2(x + 6., plot.center().y),
                Align2::LEFT_CENTER,
                label,
                bold(13.),
                t.sub,
            );
        }
        let x = plot.left() + self.x(day(today), plot.width());
        if plot.x_range().contains(x) {
            axis.circle_filled(pos2(x, plot.bottom() - 4.), 4., t.accent);
        }
        if let Some(pos) = hover {
            let d = self.at(pos.x - plot.left(), plot.width());
            response.on_hover_text(format!("{d}\nWheel to zoom here • Drag to pan"));
        }
    }

    fn overview(&mut self, ui: &mut Ui, t: Palette, timeline: &Timeline, matches: &[usize]) {
        let Some((lo, hi)) = extent(timeline, matches) else {
            return;
        };
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::click_and_drag());
        let p = ui.painter();
        p.rect_filled(r, 7, t.surface);
        let track = r.shrink2(vec2(100., 2.));
        let span = (hi - lo).max(14.) * 1.1;
        let base = (lo + hi - span) * 0.5;
        let project = |n| track.left() + ((n - base) / span) as f32 * track.width();
        p.text(
            r.left_center() + vec2(10., 0.),
            Align2::LEFT_CENTER,
            date(lo + 0.5),
            bold(13.),
            t.sub,
        );
        p.text(
            r.right_center() - vec2(10., 0.),
            Align2::RIGHT_CENTER,
            date(hi - 0.5),
            bold(13.),
            t.sub,
        );
        let mut counts = vec![0u32; (track.width() / 3.) as usize + 1];
        for &index in matches {
            let x = project(day(timeline.events[index].start)) - track.left();
            counts[(x / 3.) as usize] += 1;
        }
        let max = counts.iter().copied().max().unwrap_or(1).max(1) as f32;
        for (bin, count) in counts.into_iter().enumerate().filter(|(_, n)| *n > 0) {
            let h = 5. + 15. * (count as f32 / max).sqrt();
            let x = track.left() + bin as f32 * 3.;
            p.vline(
                x,
                track.center().y - h * 0.5..=track.center().y + h * 0.5,
                Stroke::new(2_f32, t.sub),
            );
        }
        let a = project(self.start()).clamp(track.left(), track.right() - 3.);
        let b = project(self.start() + self.days).clamp(a + 3., track.right());
        let viewport = Rect::from_min_max(pos2(a, track.top()), pos2(b, track.bottom()));
        p.rect_filled(viewport, 4, t.accent.gamma_multiply(0.16));
        p.rect_stroke(
            viewport,
            4,
            Stroke::new(1_f32, t.accent),
            StrokeKind::Inside,
        );
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let f = ((pos.x - track.left()) / track.width()).clamp(0., 1.);
            self.set(base + span * f64::from(f), self.days);
        }
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("All matching starts • Click or drag to jump");
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        t: Palette,
        timeline: &Timeline,
        matches: &[usize],
        selected: Option<usize>,
        today: NaiveDate,
    ) -> Option<Action> {
        let mut action = self
            .controls(ui, t, timeline, matches, today)
            .then_some(Action::Jump);
        ui.spacing_mut().item_spacing.y = 4.;
        self.axis(ui, t, today);
        let overview = ui.available_height() >= 245. && ui.available_width() > 280.;
        let height = (ui.available_height() - if overview { 34. } else { 0. }).max(60.);
        egui::ScrollArea::vertical()
            .id_salt(("timeline-lanes", &timeline.name))
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                let width = ui.available_width().max(GUTTER + 80.);
                let plot_width = width - GUTTER - 12.;
                let (lanes, total) = layout(self, timeline, matches, plot_width);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(width, height.max(total)), Sense::click_and_drag());
                let plot = plot_rect(rect);
                self.drag(ui, &response, plot.width());
                let hover = response.hover_pos().filter(|p| plot.contains(*p));
                let mut hit = None;
                let mut lane_at_pointer = None;
                let reveal = self.reveal.take();
                let empty_window = lanes.iter().all(|lane| lane.bars.is_empty());
                let ticks = self.ticks(plot.width());
                let p = ui.painter();
                p.rect_filled(rect, 8, t.panel);
                for lane in lanes {
                    let y = rect.top() + lane.top;
                    let band = Rect::from_min_size(pos2(rect.left(), y), vec2(width, lane.height));
                    let color = t.series[lane.color % t.series.len()];
                    if ui.is_rect_visible(band) {
                        let label_y = y.max(ui.clip_rect().top()).min(band.bottom() - 52.);
                        let name_rect = Rect::from_min_size(
                            pos2(rect.left() + 12., label_y + 8.),
                            vec2(GUTTER - 22., 22.),
                        );
                        pulse_ui::text(ui, name_rect, lane.name, bold(14.), color, Align::Min);
                        pulse_ui::text(
                            ui,
                            name_rect.translate(vec2(0., 20.)),
                            &format!("{} events", lane.count),
                            FontId::proportional(13.),
                            t.sub,
                            Align::Min,
                        );
                        p.rect_filled(
                            Rect::from_min_size(
                                pos2(rect.left() + 2., label_y + 12.),
                                vec2(3., 31.),
                            ),
                            2,
                            color,
                        );
                        p.hline(rect.x_range(), band.bottom(), Stroke::new(1_f32, t.line));
                        p.vline(plot.left(), band.y_range(), Stroke::new(1_f32, t.line));
                        if self.days <= 45. {
                            for n in self.start().floor() as i32
                                ..=(self.start() + self.days).ceil() as i32
                            {
                                if date(f64::from(n)).weekday().number_from_monday() >= 6 {
                                    let a = plot.left() + self.x(f64::from(n) - 0.5, plot.width());
                                    let b = plot.left() + self.x(f64::from(n) + 0.5, plot.width());
                                    let weekend =
                                        Rect::from_min_max(pos2(a, y), pos2(b, band.bottom()))
                                            .intersect(plot);
                                    if weekend.is_positive() {
                                        p.rect_filled(weekend, 0, t.surface);
                                    }
                                }
                            }
                        }
                        for (d, _) in &ticks {
                            let x = plot.left() + self.x(day(*d), plot.width());
                            p.vline(x, band.y_range(), Stroke::new(1_f32, t.line));
                        }
                        let x = plot.left() + self.x(day(today), plot.width());
                        if plot.x_range().contains(x) {
                            p.vline(x, band.y_range(), Stroke::new(1.5_f32, t.accent));
                        }
                        if hover.is_some_and(|pos| band.contains(pos)) {
                            lane_at_pointer = Some(lane.name.to_owned());
                        }
                    }
                    for bar in lane.bars {
                        let center = y + 11. + (bar.row as f32 + 0.5) * ROW;
                        let bounds = Rect::from_min_max(
                            pos2(plot.left() + bar.left, center - 15.),
                            pos2(plot.left() + bar.right, center + 15.),
                        );
                        if reveal == Some(bar.index) {
                            ui.scroll_to_rect(bounds.expand(4.), Some(Align::Center));
                        }
                        if !ui.is_rect_visible(bounds) {
                            continue;
                        }
                        let hovered = hover.is_some_and(|pos| bounds.contains(pos));
                        if hovered {
                            hit = Some(bar.index);
                        }
                        let event = &timeline.events[bar.index];
                        bar.paint(
                            ui,
                            t,
                            bounds,
                            event,
                            color,
                            hovered || selected == Some(bar.index),
                        );
                    }
                }
                if empty_window {
                    let center = plot.intersect(ui.clip_rect()).center();
                    let hint = Rect::from_center_size(center, vec2(plot.width().min(320.), 32.));
                    p.rect_filled(hint, 7, t.surface);
                    pulse_ui::text(
                        ui,
                        hint.shrink(3.),
                        "No dates in view • Press Home to fit",
                        bold(14.),
                        t.sub,
                        Align::Center,
                    );
                }
                if let Some(pos) = hover {
                    let d = self.at(pos.x - plot.left(), plot.width());
                    if let Some(i) = hit {
                        let event = &timeline.events[i];
                        if response.double_clicked() {
                            action = Some(Action::Edit(i));
                        } else if response.clicked() {
                            action = Some(Action::Select(i));
                        }
                        response
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_ui(|ui| {
                                ui.set_max_width(340.);
                                ui.strong(&event.title);
                                ui.label(small(t, format!("{} • {}", event.dates(), event.lane)));
                                if !event.notes.is_empty() {
                                    ui.label(event.notes.chars().take(240).collect::<String>());
                                }
                                ui.label(small(t, "Double-click to edit"));
                            });
                    } else {
                        if response.double_clicked() {
                            action = Some(Action::Add(d, lane_at_pointer));
                        }
                        p.vline(pos.x, plot.y_range(), Stroke::new(1_f32, t.sub));
                        response
                            .on_hover_cursor(CursorIcon::Grab)
                            .on_hover_text(format!("{d} • Double-click to add"));
                    }
                }
            });
        if overview {
            self.overview(ui, t, timeline, matches);
        }
        action
    }
}

fn plot_rect(mut rect: Rect) -> Rect {
    rect.min.x += GUTTER;
    rect.max.x -= 12.;
    rect
}

struct Lane<'a> {
    name: &'a str,
    color: usize,
    count: usize,
    top: f32,
    height: f32,
    bars: Vec<Bar>,
}

struct Bar {
    index: usize,
    left: f32,
    right: f32,
    start: f32,
    end: f32,
    row: usize,
}

impl Bar {
    fn paint(
        &self,
        ui: &Ui,
        t: Palette,
        bounds: Rect,
        event: &Event,
        color: Color32,
        active: bool,
    ) {
        let p = ui.painter();
        let mut text = bounds.shrink2(vec2(8., 1.));
        p.rect_filled(
            bounds,
            7,
            t.panel
                .lerp_to_gamma(color, if active { 0.24 } else { 0.12 }),
        );
        if active {
            p.rect_stroke(bounds, 7, Stroke::new(1.5_f32, color), StrokeKind::Inside);
        }
        let x = bounds.left() + self.start - self.left;
        if event.end.is_some() {
            let a = x.min(bounds.right() - 3.).max(bounds.left());
            let b = (x + self.end - self.start).max(a + 3.).min(bounds.right());
            let bar =
                Rect::from_min_max(pos2(a, bounds.bottom() - 5.), pos2(b, bounds.bottom() - 1.));
            p.rect_filled(bar, 2, color);
            text.max.y -= 3.;
        } else {
            let c = pos2(
                x.clamp(bounds.left() + 7., bounds.right() - 7.),
                bounds.center().y,
            );
            let pts = [vec2(-6., 0.), vec2(0., -7.), vec2(6., 0.), vec2(0., 7.)].map(|v| c + v);
            p.add(Shape::convex_polygon(pts.to_vec(), color, Stroke::NONE));
            if c.x < bounds.center().x {
                text.min.x = c.x + 11.;
            } else {
                text.max.x = c.x - 11.;
            }
        }
        pulse_ui::text(
            ui,
            text,
            &event.title,
            bold(14.),
            if active { color } else { t.ink },
            Align::Min,
        );
    }
}

fn layout<'a>(
    chart: &Chart,
    timeline: &'a Timeline,
    matches: &[usize],
    width: f32,
) -> (Vec<Lane<'a>>, f32) {
    let mut groups = BTreeMap::new();
    for (color, name) in timeline.lanes().into_iter().enumerate() {
        groups.insert(
            name,
            Lane {
                name,
                color,
                top: 0.,
                height: 0.,
                bars: vec![],
                count: 0,
            },
        );
    }
    for &index in matches {
        let event = &timeline.events[index];
        let lane = groups.get_mut(event.lane.as_str()).unwrap();
        lane.count += 1;
        let milestone = event.end.is_none();
        let edge = if milestone { 0. } else { 0.5 };
        let start = chart.x(day(event.start) - edge, width);
        let end = chart.x(day(event.last()) + edge, width);
        if end < 0. || start > width {
            continue;
        }
        let (start, end) = (start.max(0.), end.min(width));
        let label = (event.title.chars().count() as f32 * 8. + 36.)
            .clamp(76., 206.)
            .min(width);
        let size = (end - start).max(label);
        let left = if milestone && start + label > width && start > label {
            start - label + 12.
        } else {
            start - if milestone { 12. } else { 0. }
        }
        .clamp(0., width - size);
        lane.bars.push(Bar {
            index,
            left,
            right: left + size,
            start,
            end,
            row: 0,
        });
    }
    let mut offset = 0.;
    let lanes = groups
        .into_values()
        .filter(|lane| lane.count > 0)
        .map(|mut lane| {
            // Assign the earliest free track first, including the width of text, not just dates.
            lane.bars.sort_by(|a, b| a.left.total_cmp(&b.left));
            let mut rows = BinaryHeap::<Reverse<(i32, usize)>>::new();
            for bar in &mut lane.bars {
                let row = if rows
                    .peek()
                    .is_some_and(|Reverse((end, _))| *end as f32 + 5. <= bar.left)
                {
                    let Reverse((_, index)) = rows.pop().unwrap();
                    index
                } else {
                    rows.len()
                };
                bar.row = row;
                rows.push(Reverse((bar.right.ceil() as i32, row)));
            }
            lane.top = offset;
            lane.height = 22. + ROW * rows.len().max(1) as f32;
            offset += lane.height;
            lane
        })
        .collect();
    (lanes, offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::parse_date;
    use std::sync::Arc;

    #[test]
    fn zoom_anchors_the_cursor_and_pan_stays_within_the_calendar() {
        let mut chart = Chart::new(parse_date("2024-01-01").unwrap());
        let old = chart.at(120., 600.);
        chart.zoom(0.5, 0.2);
        assert_eq!(chart.at(120., 600.), old);
        chart.pan(-1_000_000.);
        assert_eq!(chart.at(0., 600.), parse_date("0001-01-01").unwrap());
        chart.pan(1_000_000.);
        assert_eq!(chart.at(600., 600.), parse_date("9999-12-31").unwrap());
        chart.zoom(1_000_000., 0.);
        assert!(chart.ticks(540.).len() <= 6);
        assert_eq!(date(LAST_DAY).to_string(), "9999-12-31");
    }

    #[test]
    fn collisions_stack_but_distinct_lanes_and_non_overlapping_labels_reuse_space() {
        let make = |when, lane: &str| {
            Arc::new(Event {
                title: "Note".into(),
                start: date(when),
                end: None,
                lane: lane.into(),
                notes: String::new(),
            })
        };
        let timeline = Timeline {
            name: "Events".into(),
            events: vec![
                make(100., "A"),
                make(100., "A"),
                make(100., "B"),
                make(150., "A"),
            ],
        };
        let mut chart = Chart::new(date(100.));
        chart.fit(&timeline, &[0, 1, 2, 3]);
        let (lanes, _) = layout(&chart, &timeline, &[0, 1, 2, 3], 600.);
        assert_eq!(lanes.len(), 2);
        assert_ne!(lanes[0].bars[0].row, lanes[0].bars[1].row);
        assert!(lanes[0].bars[2].row < 2);
        assert_eq!(lanes[1].bars[0].row, 0);
        chart.pan(5.);
        let (lanes, _) = layout(&chart, &timeline, &[0, 3], 600.);
        assert!(lanes[0].bars.is_empty());
    }
}
