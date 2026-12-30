#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chart;
mod editor;
mod model;
mod storage;

use chart::{Action, Chart};
use chrono::{Local, NaiveDate};
use editor::{Dialog, Editor, Form, Outcome};
use model::{Edit, Filters, History, Kind, Library, Timeline};
use pulse_ui::{Shell, eframe, egui::*, glyph_button, primary, section, small};
use std::{path::PathBuf, time::Duration};
use storage::Task;

const TIMELINE: usize = 0;
const EVENTS: usize = 1;
const LIBRARY: usize = 2;

fn main() {
    pulse_ui::run("Timeline", |cc, shell| App::new(shell, &cc.egui_ctx));
}

struct App {
    shell: Shell,
    page: usize,
    history: History,
    filters: Filters,
    selection: Option<usize>,
    chart: Chart,
    reveal_row: bool,
    editor: Option<Editor>,
    path: PathBuf,
    loading: Option<Task<Library>>,
    load_error: Option<String>,
    dirty: bool,
    saving: Option<Task<()>>,
    save_error: Option<String>,
    transfer: Option<Task<Option<Library>>>,
    waiting_close: bool,
    allow_close: bool,
}

impl App {
    fn new(shell: Shell, ctx: &Context) -> Self {
        let path = shell.dir.join("timelines.json");
        let mut app = Self {
            shell,
            page: TIMELINE,
            history: History::new(Library::new()),
            chart: Chart::new(Local::now().date_naive()),
            filters: Filters::default(),
            selection: None,
            reveal_row: false,
            editor: None,
            path,
            loading: None,
            load_error: None,
            dirty: false,
            saving: None,
            save_error: None,
            transfer: None,
            waiting_close: false,
            allow_close: false,
        };
        app.load(ctx);
        app
    }

    fn load(&mut self, ctx: &Context) {
        self.load_error = None;
        let path = self.path.clone();
        self.loading = Some(Task::start(ctx, move |cancel| storage::load(&path, cancel)));
    }

    fn poll(&mut self) {
        if let Some(result) = self.loading.as_ref().and_then(Task::poll) {
            self.loading = None;
            match result {
                Ok(library) => {
                    self.history = History::new(library);
                    self.reset_view();
                }
                Err(e) => self.load_error = Some(e),
            }
        }
        if let Some(result) = self.saving.as_ref().and_then(Task::poll) {
            self.saving = None;
            if let Err(e) = result {
                self.save_error = Some(e);
                self.dirty = true;
                self.waiting_close = false;
            }
        }
        if let Some(result) = self.transfer.as_ref().and_then(Task::poll) {
            self.transfer = None;
            match result {
                Ok(None) => self.shell.notice("Export saved."),
                Ok(Some(library)) => self.open(Dialog::Import(library)),
                Err(e) if e == "Canceled" => self.shell.notice("Transfer canceled."),
                Err(e) => self.open(Dialog::Error(e)),
            }
        }
    }

    fn save_and_close(&mut self, ctx: &Context) {
        if self.dirty && self.save_error.is_none() && self.saving.is_none() {
            let path = self.path.clone();
            let snapshot = self.history.live.clone();
            self.saving = Some(Task::start(ctx, move |_| storage::save(&path, &snapshot)));
            self.dirty = false;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.request_repaint();
            if let Some(editor) = &mut self.editor {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                editor.error = Some("Finish or cancel this dialog before closing.".into());
            } else if self.transfer.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.waiting_close = self.save_error.is_none();
            } else if self.save_error.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.open(Dialog::Exit);
            } else if self.saving.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.waiting_close = true;
            }
        }
        if self.waiting_close
            && self.saving.is_none()
            && self.transfer.is_none()
            && self.editor.is_none()
        {
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.saving.is_some() || self.loading.is_some() || self.transfer.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }

    fn open(&mut self, dialog: Dialog) {
        self.editor = Some(Editor::new(dialog));
    }

    fn import(&mut self, ctx: &Context, path: Option<PathBuf>) {
        let source = path.or_else(|| {
            rfd::FileDialog::new()
                .set_title("Import into a new timeline")
                .add_filter("Timeline JSON or CSV", &["json", "csv"])
                .pick_file()
        });
        if let Some(path) = source {
            self.transfer = Some(Task::start(ctx, move |cancel| {
                storage::import(&path, cancel).map(Some)
            }));
        }
    }

    fn export(&mut self, ctx: &Context, csv: bool, all: bool) {
        let extension = if csv { "csv" } else { "json" };
        let name = if all { "Timeline library" } else { "Timeline" };
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("Export to a new file")
            .add_filter(extension.to_uppercase(), &[extension])
            .set_file_name(format!("{name}.{extension}"))
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension(extension);
        }
        let library = if all {
            self.history.live.clone()
        } else {
            let Some(timeline) = self.history.live.current() else {
                return;
            };
            Library::single(timeline.clone())
        };
        self.transfer = Some(Task::start(ctx, move |cancel| {
            storage::export(&path, &library, csv, cancel).map(|()| None)
        }));
    }

    fn reset_view(&mut self) {
        self.filters = Filters::default();
        self.selection = None;
        self.chart = Chart::new(Local::now().date_naive());
        if let Some(timeline) = self.history.live.current() {
            self.chart.fit(timeline, &self.filters.matching(timeline));
        }
    }

    fn select_timeline(&mut self, index: usize) {
        if self.history.live.active != Some(index) {
            self.history.live.active = Some(index);
            self.dirty = true;
            self.reset_view();
        }
        self.page = TIMELINE;
    }

    fn commit(&mut self, edit: Edit) -> Result<(), String> {
        let open = matches!(edit, Edit::New(..) | Edit::Import(..));
        let stay = matches!(edit, Edit::Rename(..));
        let selected = self.history.apply(edit)?;
        self.dirty = true;
        if let Some(index) = selected {
            let timeline = self.history.live.current().unwrap();
            if !self.filters.matching(timeline).contains(&index) {
                self.filters = Filters::default();
            }
            self.selection = Some(index);
            self.chart.focus(timeline, index);
            self.reveal_row = true;
        } else if !stay {
            self.reset_view();
        }
        if open {
            self.page = TIMELINE;
        }
        Ok(())
    }

    fn travel(&mut self, redo: bool) {
        if self.history.travel(redo) {
            self.reset_view();
            self.dirty = true;
            self.shell.notice(if redo {
                "Change redone."
            } else {
                "Change undone."
            });
        }
    }

    fn handle(&mut self, action: Action) {
        match action {
            Action::Jump => self.open(Dialog::Jump(self.chart.middle().to_string())),
            Action::Select(index) => self.selection = Some(index),
            Action::Edit(i) => {
                let Some(timeline) = self.history.live.current() else {
                    return;
                };
                let form = Form::from_event(&timeline.events[i]);
                self.open(Dialog::Entry(Some(i), form));
            }
            Action::Add(date, lane) => {
                let form = Form::new(date, lane.or_else(|| self.filters.lane.clone()));
                self.open(Dialog::Entry(None, form));
            }
        }
    }

    fn shortcuts(&mut self, ctx: &Context, today: NaiveDate) {
        let key = |mods, key| ctx.input_mut(|i| i.consume_key(mods, key));
        if key(Modifiers::CTRL, Key::O) {
            self.import(ctx, None);
        } else if key(Modifiers::CTRL | Modifiers::SHIFT, Key::N) {
            self.open(Dialog::Name(None, String::new()));
        } else if key(Modifiers::CTRL, Key::N) {
            if self.history.live.active.is_none() || self.page == LIBRARY {
                self.open(Dialog::Name(None, String::new()));
            } else {
                self.handle(Action::Add(today, None));
            }
        } else if key(Modifiers::CTRL, Key::G) && self.history.live.active.is_some() {
            self.handle(Action::Jump);
        } else if !ctx.wants_keyboard_input() {
            if key(Modifiers::CTRL, Key::Z) {
                self.travel(false);
            } else if key(Modifiers::CTRL, Key::Y) {
                self.travel(true);
            } else if self.page != LIBRARY
                && let Some(timeline) = self.history.live.current()
            {
                if key(Modifiers::NONE, Key::Home) {
                    self.chart.fit(timeline, &self.filters.matching(timeline));
                } else if key(Modifiers::NONE, Key::ArrowLeft) {
                    self.chart.pan(-0.5);
                } else if key(Modifiers::NONE, Key::ArrowRight) {
                    self.chart.pan(0.5);
                } else if key(Modifiers::NONE, Key::Minus) {
                    self.chart.zoom(1.8, 0.5);
                } else if key(Modifiers::NONE, Key::Plus) || key(Modifiers::NONE, Key::Equals) {
                    self.chart.zoom(1. / 1.8, 0.5);
                } else if let Some(i) = self.selection {
                    if key(Modifiers::NONE, Key::Delete) {
                        self.open(Dialog::Delete(i, timeline.events[i].title.clone()));
                    } else if key(Modifiers::NONE, Key::Enter) {
                        self.handle(Action::Edit(i));
                    }
                }
            }
        }
    }

    fn history_controls(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled_ui(self.history.can_redo(), |ui| {
                glyph_button(ui, "\u{e7a6}", "Redo (Ctrl+Y)")
            })
            .inner
            .clicked()
        {
            self.travel(true);
        }
        if ui
            .add_enabled_ui(self.history.can_undo(), |ui| {
                glyph_button(ui, "\u{e7a7}", "Undo (Ctrl+Z)")
            })
            .inner
            .clicked()
        {
            self.travel(false);
        }
    }

    fn landing(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        pulse_ui::header(ui, "Your timelines", |ui| self.history_controls(ui));
        ui.add_space(18.);
        pulse_ui::panel(ui, t, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(26.);
                let (r, _) = ui.allocate_exact_size(vec2(246., 66.), Sense::hover());
                let p = ui.painter();
                for (n, color) in [t.series[2], t.accent, t.series[1]].into_iter().enumerate() {
                    let y = r.top() + 9. + n as f32 * 22.;
                    p.hline(r.x_range(), y, Stroke::new(1_f32, t.line));
                    p.circle_filled(pos2(r.left() + 14. + n as f32 * 58., y), 5., color);
                    p.rect_filled(
                        Rect::from_min_size(
                            pos2(r.left() + 28. + n as f32 * 58., y - 5.),
                            vec2(70., 10.),
                        ),
                        5,
                        color,
                    );
                }
                ui.heading("Map a story through time");
                ui.label(small(
                    t,
                    "Build a personal history or project roadmap, one milestone or span at a time.",
                ));
                ui.add_space(10.);
                if primary(ui, t, "Create a timeline").clicked() {
                    self.open(Dialog::Name(None, String::new()));
                }
                if ui.button("Import JSON or CSV…").clicked() {
                    self.import(ui.ctx(), None);
                }
                ui.add_space(12.);
                ui.label(small(t, "Stored locally • No activity tracking or sync"));
                ui.add_space(16.);
            });
        });
    }

    fn library(&mut self, ui: &mut Ui) {
        let t = self.shell.t;
        pulse_ui::header(ui, "Library", |ui| {
            if primary(ui, t, "New timeline").clicked() {
                self.open(Dialog::Name(None, String::new()));
            }
            if ui
                .button("Import…")
                .on_hover_text("Choose JSON or CSV (Ctrl+O)")
                .clicked()
            {
                self.import(ui.ctx(), None);
            }
            self.history_controls(ui);
        });
        let library = self.history.live.clone();
        ScrollArea::vertical().id_salt("library").show(ui, |ui| {
            pulse_ui::panel(ui, t, |ui| {
                ui.horizontal(|ui| {
                    ui.label(section(format!("{} timelines • {} events", library.timelines.len(), library.count())));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!library.timelines.is_empty(), Button::new("Backup all • JSON")).clicked() {
                            self.export(ui.ctx(), false, true);
                        }
                    });
                });
                ui.label(small(t, "Drop a Timeline JSON or UTF-8 CSV to review before adding. Imports never replace existing data."));
                ui.label(small(t, "CSV header: title,start,end,lane,notes  •  Dates: YYYY-MM-DD. Use JSON for lossless backups."));
                if let Some(timeline) = library.current() {
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Export JSON").clicked() { self.export(ui.ctx(), false, false); }
                        if ui.add_enabled(!timeline.events.is_empty(), Button::new("Export CSV")).clicked() {
                            self.export(ui.ctx(), true, false);
                        }
                        ui.add(Label::new(small(t, format!("Active: {}", timeline.name))).truncate()).on_hover_text(&timeline.name);
                    });
                }
            });
            for (i, timeline) in library.timelines.iter().enumerate() {
                ui.push_id(i, |ui| {
                    pulse_ui::panel(ui, t, |ui| {
                        ui.horizontal(|ui| {
                            let active = Some(i) == library.active;
                            let width = (ui.available_width() - 215.).max(90.);
                            ui.allocate_ui_with_layout(vec2(width, 54.), Layout::top_down(Align::Min), |ui| {
                                ui.set_width(width);
                                ui.spacing_mut().item_spacing.y = 3.;
                                let text = section(&timeline.name).color(if active { t.accent } else { t.ink });
                                ui.add(Label::new(text).truncate()).on_hover_text(&timeline.name);
                                let extent = timeline.range().map(|(a,b)| format!(" • {a} – {b}")).unwrap_or_default();
                                let summary = format!("{} events • {} lanes{extent}", timeline.events.len(), timeline.lanes().len());
                                ui.add(Label::new(small(t, summary)).truncate());
                            });
                            if ui.button("Open").clicked() { self.select_timeline(i); }
                            if glyph_button(ui, "\u{e70f}", "Rename timeline").clicked() {
                                self.open(Dialog::Name(Some(i), timeline.name.clone()));
                            }
                            if glyph_button(ui, "\u{e8c8}", "Duplicate as a new timeline").clicked()
                                && let Err(e) = self.commit(Edit::Import(vec![timeline.clone()]))
                            {
                                self.shell.notice(e);
                            }
                            if glyph_button(ui, "\u{e74d}", "Delete timeline…").clicked() {
                                self.open(Dialog::Remove(i, timeline.name.clone(), timeline.events.len()));
                            }
                        });
                    });
                });
            }
        });
    }

    fn filter_bar(&mut self, ui: &mut Ui, timeline: &Timeline) -> Vec<usize> {
        let before = self.filters.clone();
        let t = self.shell.t;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 410.).max(112.);
            pulse_ui::search(
                ui,
                &mut self.filters.query,
                "Search events, notes, dates…",
                width,
            );
            let label = self.filters.lane.as_deref().unwrap_or("All lanes");
            ComboBox::from_id_salt("filter-lane")
                .selected_text(label)
                .width(157.)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filters.lane, None, "All lanes");
                    for lane in timeline.lanes() {
                        ui.selectable_value(&mut self.filters.lane, Some(lane.into()), lane);
                    }
                });
            let rename = ui.add_enabled_ui(self.filters.lane.is_some(), |ui| {
                glyph_button(ui, "\u{e70f}", "Rename or merge the filtered lane")
            });
            if rename.inner.clicked()
                && let Some(lane) = &self.filters.lane
            {
                self.open(Dialog::Lane(lane.clone(), lane.clone()));
            }
            ComboBox::from_id_salt("filter-kind")
                .width(115.)
                .selected_text(self.filters.kind.label())
                .show_ui(ui, |ui| {
                    for kind in [Kind::All, Kind::Milestones, Kind::Spans] {
                        ui.selectable_value(&mut self.filters.kind, kind, kind.label());
                    }
                });
            if glyph_button(ui, "\u{e711}", "Clear filters").clicked() {
                self.filters = Filters::default();
            }
        });
        let matches = self.filters.matching(timeline);
        if before != self.filters {
            self.selection = None;
            self.chart.fit(timeline, &matches);
        }
        if matches.is_empty() {
            pulse_ui::empty(
                ui,
                t,
                "\u{e721}",
                "No matching events",
                "Check the lane, event type and search text.",
            );
            if ui.button("Clear filters").clicked() {
                self.filters = Filters::default();
                self.chart.fit(timeline, &self.filters.matching(timeline));
            }
        }
        matches
    }

    fn event_list(&mut self, ui: &mut Ui, timeline: &Timeline, matches: &[usize]) {
        let t = self.shell.t;
        fn cells<'a>(
            title: &'a str,
            lane: &'a str,
            dates: &'a str,
            duration: &'a str,
        ) -> [(&'a str, f32, Align); 4] {
            [
                (title, 0.33, Align::Min),
                (lane, 0.19, Align::Min),
                (dates, 0.32, Align::Min),
                (duration, 0.16, Align::Max),
            ]
        }
        pulse_ui::row(
            ui,
            t,
            &cells("Title", "Lane", "Dates", "Length"),
            true,
            false,
        );
        let mut area = ScrollArea::vertical()
            .id_salt(("events", &timeline.name))
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.reveal_row)
            && let Some(row) = matches.iter().position(|&i| self.selection == Some(i))
        {
            area = area
                .vertical_scroll_offset(row as f32 * (pulse_ui::ROW + ui.spacing().item_spacing.y));
        }
        area.show_rows(ui, pulse_ui::ROW, matches.len(), |ui, range| {
            for &i in &matches[range] {
                let event = &timeline.events[i];
                let dates = event.dates();
                let duration = event.duration();
                let r = pulse_ui::row(
                    ui,
                    t,
                    &cells(&event.title, &event.lane, &dates, &duration),
                    false,
                    self.selection == Some(i),
                );
                if r.double_clicked() {
                    self.handle(Action::Edit(i));
                } else if r.clicked() {
                    self.selection = Some(i);
                    self.chart.focus(timeline, i);
                }
                r.on_hover_text(format!(
                    "{}\n{} • {}\n{}",
                    event.title,
                    event.lane,
                    dates,
                    event.notes.chars().take(260).collect::<String>()
                ));
            }
        });
    }

    fn selection_bar(&mut self, ui: &mut Ui, timeline: &Timeline, matches: &[usize]) {
        let t = self.shell.t;
        ui.horizontal(|ui| {
            let position = self
                .selection
                .and_then(|i| matches.iter().position(|n| *n == i));
            let mut go = None;
            if glyph_button(ui, "\u{e76b}", "Previous match").clicked() {
                go = Some(
                    position
                        .unwrap_or(0)
                        .checked_sub(1)
                        .unwrap_or(matches.len() - 1),
                );
            }
            if glyph_button(ui, "\u{e76c}", "Next match").clicked() {
                go = Some(position.map(|n| (n + 1) % matches.len()).unwrap_or(0));
            }
            if let Some(n) = go {
                let index = matches[n];
                self.chart.focus(timeline, index);
                self.selection = Some(index);
                self.reveal_row = true;
            }
            if let Some(i) = self.selection {
                let event = &timeline.events[i];
                let width = (ui.available_width() - 208.).max(90.);
                ui.allocate_ui_with_layout(vec2(width, 52.), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.add(Label::new(RichText::new(&event.title).strong()).truncate())
                        .on_hover_text(&event.title);
                    let detail =
                        format!("{} • {} • {}", event.dates(), event.duration(), event.lane);
                    ui.add(Label::new(small(t, &detail)).truncate())
                        .on_hover_text(format!("{detail}\n{}", event.notes));
                });
                if primary(ui, t, "Edit").clicked() {
                    self.handle(Action::Edit(i));
                }
                if glyph_button(ui, "\u{e8c8}", "Duplicate event").clicked() {
                    self.open(Dialog::Entry(None, Form::from_event(event)));
                }
                if glyph_button(ui, "\u{e74d}", "Delete event…").clicked() {
                    self.open(Dialog::Delete(i, event.title.clone()));
                }
                if glyph_button(ui, "\u{e81d}", "Show on timeline").clicked() {
                    self.page = TIMELINE;
                    self.chart.focus(timeline, i);
                }
            } else {
                pulse_ui::badge(
                    ui,
                    t,
                    &format!("{} / {} events", matches.len(), timeline.events.len()),
                );
                let hint = if self.page == EVENTS {
                    "Select a row to jump, edit or duplicate."
                } else {
                    "Select an event • Double-click any date to add"
                };
                ui.add(Label::new(small(t, hint)).truncate());
            }
        });
    }

    fn workspace(&mut self, ui: &mut Ui, today: NaiveDate) {
        let t = self.shell.t;
        ui.horizontal(|ui| {
            let mut index = self.history.live.active.unwrap();
            let name = &self.history.live.timelines[index].name;
            ComboBox::from_id_salt("timeline-list")
                .width((ui.available_width() - 358.).clamp(175., 410.))
                .selected_text(RichText::new(name).font(pulse_ui::bold(18.)))
                .truncate()
                .show_ui(ui, |ui| {
                    for (i, item) in self.history.live.timelines.iter().enumerate() {
                        ui.selectable_value(&mut index, i, &item.name);
                    }
                });
            if Some(index) != self.history.live.active {
                self.select_timeline(index);
            }
            if glyph_button(ui, "\u{e8b7}", "Manage timelines • Import and export").clicked() {
                self.page = LIBRARY;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, t, "+ Event")
                    .on_hover_text("New event (Ctrl+N)")
                    .clicked()
                {
                    self.handle(Action::Add(today, None));
                }
                self.history_controls(ui);
                if ui.available_width() > 92. {
                    let status = if self.save_error.is_some() {
                        "Not saved"
                    } else if self.dirty || self.saving.is_some() {
                        "Saving…"
                    } else {
                        "Saved locally"
                    };
                    ui.label(small(t, status));
                }
            });
        });
        let Some(timeline) = self.history.live.current().cloned() else {
            return;
        };
        if timeline.events.is_empty() {
            ui.add_space(18.);
            pulse_ui::empty(
                ui,
                t,
                "\u{e787}",
                "Add the first event",
                "Mark a single day or a span of dates. A lane groups related events on the same track.",
            );
            if primary(ui, t, "Add an event").clicked() {
                self.handle(Action::Add(today, None));
            }
            return;
        }
        let matches = self.filter_bar(ui, &timeline);
        if matches.is_empty() {
            return;
        }
        let available = vec2(
            ui.available_width(),
            (ui.available_height() - 66.).max(170.),
        );
        ui.allocate_ui_with_layout(available, Layout::top_down(Align::Min), |ui| {
            if self.page == EVENTS {
                self.event_list(ui, &timeline, &matches);
            } else if let Some(action) =
                self.chart
                    .show(ui, t, &timeline, &matches, self.selection, today)
            {
                self.handle(action);
            }
        });
        self.selection_bar(ui, &timeline, &matches);
    }

    fn modal(&mut self, ctx: &Context, today: NaiveDate) {
        if let Some(mut editor) = self.editor.take() {
            let current = self.history.live.current().map(AsRef::as_ref);
            match editor.show(ctx, self.shell.t, current, today) {
                Some(Outcome::Cancel) => {}
                Some(Outcome::Jump(date)) => {
                    self.chart.jump(date);
                    self.page = TIMELINE;
                }
                Some(Outcome::Commit(edit)) => {
                    if let Err(e) = self.commit(edit) {
                        editor.error = Some(e);
                        self.editor = Some(editor);
                    }
                }
                Some(Outcome::Exit) => {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                None => self.editor = Some(editor),
            }
        } else if self.transfer.is_some() || self.waiting_close {
            Modal::new("transfer".into())
                .frame(pulse_ui::card(self.shell.t))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        if let Some(task) = &self.transfer {
                            ui.label("Transferring file…");
                            if ui.button("Cancel").clicked() {
                                task.cancel();
                            }
                        } else {
                            ui.label("Saving changes…");
                        }
                    });
                });
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll();
        let today = Local::now().date_naive();
        ctx.request_repaint_after(Duration::from_secs(60));
        self.shell.nav(
            ctx,
            &mut self.page,
            &[
                ("\u{e81c}", "Timeline"),
                ("\u{ea37}", "Events"),
                ("\u{e8b7}", "Library"),
            ],
            "Ctrl+N   Add event\nCtrl+G   Go to date\nCtrl+F   Search",
        );
        let t = self.shell.t;
        pulse_ui::body(t).show(ctx, |ui| {
            if self.loading.is_some() {
                ui.spinner();
                ui.label("Opening your local library…");
                return;
            }
            if let Some(error) = &self.load_error {
                ui.heading("Library couldn’t be opened");
                ui.colored_label(t.danger, error);
                ui.label("Your file has not been overwritten. Restore it from a backup or move it aside, then retry.");
                ui.monospace(self.path.display().to_string());
                if primary(ui, t, "Retry").clicked() { self.load(ctx); }
                return;
            }
            if let Some(error) = self.save_error.clone() {
                ui.horizontal(|ui| {
                    if ui.button("Retry save").clicked() { self.save_error = None; }
                    ui.add(Label::new(RichText::new(format!("Changes not saved: {error}")).color(t.danger)).truncate()).on_hover_text(error);
                });
            }
            if self.editor.is_none() && self.transfer.is_none() && !self.waiting_close {
                let mut dropped = pulse_ui::dropped(ctx);
                match dropped.len() {
                    0 => self.shortcuts(ctx, today),
                    1 => self.import(ctx, dropped.pop()),
                    _ => self.shell.notice("Drop one JSON or CSV file at a time."),
                }
            }
            if self.history.live.active.is_none() {
                self.landing(ui);
            } else if self.page == LIBRARY {
                self.library(ui);
            } else {
                self.workspace(ui, today);
            }
        });
        self.modal(ctx, today);
        self.save_and_close(ctx);
        self.shell.finish(ctx);
    }
}
