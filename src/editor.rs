use crate::model::{
    Edit, Event, LANE_LIMIT, Library, NAME_LIMIT, NOTE_LIMIT, TITLE_LIMIT, Timeline, parse_date,
};
use chrono::{Datelike, Days, Months, NaiveDate};
use pulse_ui::{Palette, card, egui::*, glyph_button, primary, section, small};

pub enum Dialog {
    Name(Option<usize>, String),
    Lane(String, String),
    Entry(Option<usize>, Form),
    Jump(String),
    Delete(usize, String),
    Remove(usize, String, usize),
    Import(Library),
    Error(String),
    Exit,
}

pub enum Outcome {
    Cancel,
    Commit(Edit),
    Jump(NaiveDate),
    Exit,
}

pub struct Form {
    title: String,
    start: String,
    span: bool,
    end: String,
    lane: String,
    notes: String,
}

impl Form {
    pub fn new(when: NaiveDate, lane: Option<String>) -> Self {
        Self {
            title: String::new(),
            start: when.to_string(),
            span: false,
            end: when.to_string(),
            lane: lane.unwrap_or_else(|| "General".into()),
            notes: String::new(),
        }
    }

    pub fn from_event(event: &Event) -> Self {
        Self {
            title: event.title.clone(),
            start: event.start.to_string(),
            span: event.end.is_some(),
            end: event.last().to_string(),
            lane: event.lane.clone(),
            notes: event.notes.clone(),
        }
    }

    fn build(&self) -> Result<Event, String> {
        let event = Event {
            title: self.title.trim().into(),
            start: parse_date(&self.start).map_err(|e| format!("Start: {e}"))?,
            end: self
                .span
                .then(|| parse_date(&self.end))
                .transpose()
                .map_err(|e| format!("End: {e}"))?,
            lane: self.lane.trim().into(),
            notes: self.notes.clone(),
        };
        event.validate()?;
        Ok(event)
    }
}

impl Dialog {
    fn labels(&self) -> (&'static str, &'static str) {
        match self {
            Self::Name(None, _) => ("New timeline", "Create"),
            Self::Name(Some(_), _) => ("Rename timeline", "Rename"),
            Self::Lane(..) => ("Rename lane", "Apply"),
            Self::Entry(None, _) => ("New event", "Add event"),
            Self::Entry(Some(_), _) => ("Edit event", "Save changes"),
            Self::Jump(_) => ("Go to a date", "Go to date"),
            Self::Delete(..) => ("Delete event?", "Delete event"),
            Self::Remove(..) => ("Delete timeline?", "Delete timeline"),
            Self::Import(_) => ("Review import", "Add to library"),
            Self::Error(_) => ("File not transferred", "Close"),
            Self::Exit => ("Close with unsaved changes?", "Close without saving"),
        }
    }

    fn submit(&self) -> Result<Outcome, String> {
        let edit = match self {
            Self::Name(None, value) => Edit::New(value.trim().into()),
            Self::Name(Some(i), value) => Edit::Rename(*i, value.trim().into()),
            Self::Lane(from, to) => Edit::Lane(from.clone(), to.trim().into()),
            Self::Entry(i, form) => Edit::Put(*i, form.build()?),
            Self::Jump(date) => return Ok(Outcome::Jump(parse_date(date)?)),
            Self::Delete(i, _) => Edit::Delete(*i),
            Self::Remove(i, _, _) => Edit::Remove(*i),
            Self::Import(library) => Edit::Import(library.timelines.clone()),
            Self::Error(_) => return Ok(Outcome::Cancel),
            Self::Exit => return Ok(Outcome::Exit),
        };
        Ok(Outcome::Commit(edit))
    }
}

pub struct Editor {
    dialog: Dialog,
    focus: bool,
    dirty: bool,
    discard: bool,
    picker: Option<Picker>,
    pub error: Option<String>,
}

impl Editor {
    pub fn new(dialog: Dialog) -> Self {
        Self {
            dialog,
            focus: true,
            dirty: false,
            discard: false,
            picker: None,
            error: None,
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        t: Palette,
        current: Option<&Timeline>,
        today: NaiveDate,
    ) -> Option<Outcome> {
        let escape = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut outcome = None;
        Modal::new("editor".into()).frame(card(t)).show(ctx, |ui| {
            ui.set_width(490.);
            if self.discard {
                ui.label(section("Discard this draft?"));
                ui.label("Your changes in this editor have not been saved.");
                ui.horizontal(|ui| {
                    if primary(ui, t, "Keep editing").clicked() || escape {
                        self.discard = false;
                    }
                    if ui.button("Discard draft").clicked() {
                        outcome = Some(Outcome::Cancel);
                    }
                });
                return;
            }
            if let Some(picker) = &mut self.picker {
                let (selected, back) = picker.show(ui, t, today);
                if let Some(selected) = selected {
                    let text = selected.to_string();
                    match &mut self.dialog {
                        Dialog::Entry(_, form) if picker.end => form.end = text,
                        Dialog::Entry(_, form) => form.start = text,
                        Dialog::Jump(value) => *value = text,
                        _ => {}
                    }
                    self.dirty = !matches!(self.dialog, Dialog::Jump(_));
                    self.error = None;
                }
                if back || escape || selected.is_some() {
                    self.picker = None;
                }
                return;
            }
            let (title, submit) = self.dialog.labels();
            ui.label(section(title));
            ScrollArea::vertical()
                .id_salt("fields")
                .max_height((ctx.content_rect().height() - 200.).max(190.))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.;
                    self.fields(ui, t, current, today);
                });
            self.focus = false;
            if let Some(message) = &self.error {
                ui.colored_label(t.danger, message);
            }
            let destructive = matches!(
                self.dialog,
                Dialog::Delete(..) | Dialog::Remove(..) | Dialog::Exit
            );
            let ctrl_enter =
                !destructive && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter));
            let enter = matches!(
                self.dialog,
                Dialog::Name(..) | Dialog::Jump(..) | Dialog::Lane(..)
            ) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            let error = matches!(self.dialog, Dialog::Error(_));
            ui.horizontal(|ui| {
                let mut accepted = ctrl_enter || enter;
                if destructive {
                    accepted |= ui.button(RichText::new(submit).color(t.danger)).clicked();
                } else {
                    accepted |= primary(ui, t, submit).clicked();
                }
                if (!error && ui.button("Cancel").clicked()) || escape {
                    if self.dirty {
                        self.discard = true;
                    } else {
                        outcome = Some(Outcome::Cancel);
                    }
                } else if accepted {
                    match self.dialog.submit() {
                        Ok(value) => outcome = Some(value),
                        Err(e) => self.error = Some(e),
                    }
                }
                if matches!(self.dialog, Dialog::Entry(..)) {
                    ui.label(small(t, "Ctrl+Enter to save"));
                }
            });
        });
        outcome
    }

    fn fields(&mut self, ui: &mut Ui, t: Palette, current: Option<&Timeline>, today: NaiveDate) {
        match &mut self.dialog {
            Dialog::Name(_, name) => {
                ui.label(small(t, "Give this history a unique name."));
                self.dirty |= line(ui, name, "Timeline name", NAME_LIMIT, self.focus);
            }
            Dialog::Lane(from, to) => {
                ui.label(format!("Move all events from “{from}” to this lane:"));
                self.dirty |= line(ui, to, "Lane name", LANE_LIMIT, self.focus);
                ui.label(small(
                    t,
                    "An existing name merges the two lanes. Undo to reverse the merge.",
                ));
            }
            Dialog::Jump(value) => {
                ui.label(small(t, "Date • YYYY-MM-DD"));
                date_field(ui, value, false, &mut self.picker, self.focus, today);
            }
            Dialog::Entry(_, form) => {
                self.dirty |= line(ui, &mut form.title, "Event title", TITLE_LIMIT, self.focus);
                ui.horizontal(|ui| {
                    self.dirty |= ui
                        .selectable_value(&mut form.span, false, "Milestone")
                        .changed();
                    if ui.selectable_value(&mut form.span, true, "Span").changed() {
                        self.dirty = true;
                        if form.end < form.start {
                            form.end.clone_from(&form.start);
                        }
                    }
                    ui.label(small(t, "YYYY-MM-DD • inclusive dates"));
                });
                ui.columns(2, |cols| {
                    cols[0].label(small(t, if form.span { "Start" } else { "Date" }));
                    self.dirty |= date_field(
                        &mut cols[0],
                        &mut form.start,
                        false,
                        &mut self.picker,
                        false,
                        today,
                    );
                    if form.span {
                        cols[1].label(small(t, "End"));
                        self.dirty |= date_field(
                            &mut cols[1],
                            &mut form.end,
                            true,
                            &mut self.picker,
                            false,
                            today,
                        );
                    } else {
                        cols[1].label(small(t, "Quick pick"));
                        if cols[1].button("Today").clicked() {
                            form.start = today.to_string();
                            self.dirty = true;
                        }
                    }
                });
                ui.label(small(t, "Lane • pick a category or type a new one"));
                ui.horizontal(|ui| {
                    let lanes = current.map(Timeline::lanes).unwrap_or_default();
                    let width = if lanes.is_empty() {
                        ui.available_width()
                    } else {
                        ui.available_width() - 141.
                    };
                    let edit = TextEdit::singleline(&mut form.lane)
                        .char_limit(LANE_LIMIT)
                        .hint_text("Lane name");
                    self.dirty |= ui.add_sized([width, 32.], edit).changed();
                    if !lanes.is_empty() {
                        ComboBox::from_id_salt("lane-choice")
                            .selected_text("Use lane")
                            .width(130.)
                            .show_ui(ui, |ui| {
                                for lane in lanes {
                                    self.dirty |= ui
                                        .selectable_value(&mut form.lane, lane.to_owned(), lane)
                                        .changed();
                                }
                            });
                    }
                });
                ui.label(small(
                    t,
                    format!(
                        "Notes • optional    {} / {NOTE_LIMIT}",
                        form.notes.chars().count()
                    ),
                ));
                ScrollArea::vertical()
                    .id_salt("notes")
                    .max_height(75.)
                    .show(ui, |ui| {
                        self.dirty |= ui
                            .add(
                                TextEdit::multiline(&mut form.notes)
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY)
                                    .char_limit(NOTE_LIMIT)
                                    .hint_text("Details, context or references…"),
                            )
                            .changed();
                    });
            }
            Dialog::Delete(_, title) => {
                ui.label(format!("Remove “{title}” from this timeline?"));
                ui.label(small(
                    t,
                    "Ctrl+Z can restore the event during this session.",
                ));
            }
            Dialog::Remove(_, name, count) => {
                ui.label(format!(
                    "“{name}” and all {count} events will be removed from the library."
                ));
                ui.label(small(
                    t,
                    "Consider exporting first. Undo is available only during this session.",
                ));
            }
            Dialog::Import(library) => {
                ui.label(format!(
                    "{} timelines • {} events",
                    library.timelines.len(),
                    library.count()
                ));
                ui.label(small(
                    t,
                    "Existing histories stay intact. Duplicate names get a number.",
                ));
                for timeline in &library.timelines {
                    let extent = timeline
                        .range()
                        .map(|(a, b)| format!(" • {a} – {b}"))
                        .unwrap_or_default();
                    ui.label(format!(
                        "{}  •  {} events{extent}",
                        timeline.name,
                        timeline.events.len()
                    ));
                }
            }
            Dialog::Error(message) => {
                ui.label(message.as_str());
            }
            Dialog::Exit => {
                ui.label("Changes since the last successful save will be lost. Cancel to retry the save or export a backup from Library.");
            }
        }
    }
}

fn line(ui: &mut Ui, text: &mut String, hint: &str, limit: usize, focus: bool) -> bool {
    let r = ui.add_sized(
        [ui.available_width(), 34.],
        TextEdit::singleline(text).hint_text(hint).char_limit(limit),
    );
    if focus {
        r.request_focus();
    }
    r.changed()
}

fn date_field(
    ui: &mut Ui,
    value: &mut String,
    end: bool,
    picker: &mut Option<Picker>,
    focus: bool,
    today: NaiveDate,
) -> bool {
    ui.horizontal(|ui| {
        let edit = TextEdit::singleline(value)
            .hint_text("YYYY-MM-DD")
            .char_limit(10);
        let field = ui.add_sized([ui.available_width().min(230.) - 46., 32.], edit);
        if focus {
            field.request_focus();
        }
        if glyph_button(ui, "\u{e787}", "Pick a date").clicked() {
            let selected = parse_date(value).unwrap_or(today);
            *picker = Some(Picker {
                end,
                selected,
                month: selected.with_day(1).unwrap(),
            });
        }
        field.changed()
    })
    .inner
}

struct Picker {
    end: bool,
    selected: NaiveDate,
    month: NaiveDate,
}

impl Picker {
    fn show(&mut self, ui: &mut Ui, t: Palette, today: NaiveDate) -> (Option<NaiveDate>, bool) {
        let mut selected = None;
        ui.horizontal(|ui| {
            if glyph_button(ui, "\u{e76b}", "Previous month").clicked()
                && let Some(month) = self.month.checked_sub_months(Months::new(1))
                && month.year() >= 1
            {
                self.month = month;
            }
            ui.add_sized(
                [115., 32.],
                Label::new(section(self.month.format("%B").to_string())),
            );
            let mut year = self.month.year();
            if ui.add(DragValue::new(&mut year).range(1..=9999)).changed() {
                self.month = self.month.with_year(year).unwrap();
            }
            if glyph_button(ui, "\u{e76c}", "Next month").clicked()
                && let Some(month) = self.month.checked_add_months(Months::new(1))
                && month.year() <= 9999
            {
                self.month = month;
            }
            if ui.button("Today").clicked() {
                selected = Some(today);
            }
        });
        Grid::new("dates")
            .num_columns(7)
            .spacing([6., 4.])
            .show(ui, |ui| {
                for day in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
                    ui.add_sized([60., 25.], Label::new(small(t, day)));
                }
                ui.end_row();
                let skip = self.month.weekday().num_days_from_monday();
                for index in 0u32..42 {
                    let date = self
                        .month
                        .checked_add_days(Days::new(u64::from(index.saturating_sub(skip))))
                        .unwrap();
                    if index < skip || date.month() != self.month.month() {
                        ui.allocate_space(vec2(60., 32.));
                    } else {
                        let mut text = RichText::new(date.day().to_string());
                        if date == today {
                            text = text.color(t.accent);
                        }
                        if ui
                            .add_sized(
                                [60., 32.],
                                Button::new(text).selected(date == self.selected),
                            )
                            .clicked()
                        {
                            selected = Some(date);
                        }
                    }
                    if index % 7 == 6 {
                        ui.end_row();
                    }
                }
            });
        (selected, ui.button("Back").clicked())
    }
}
