use crate::doc::{Doc, Grouping, NO_WBS, QuickFilter, SortKey};
use crate::gantt::{self, Action, GanttView};
use crate::sample::sample_schedule;
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, RichText};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use v6_core::{
    ActivityId, ActivityKind, CriticalBy, FloatKind, LagCalendar, LevelKey, ProgressLogic, RelType,
    Relationship, ResourceId, Status, WbsId,
};
use v6_cpm::check::{Subject, Target, Thresholds, check_schedule};
use v6_cpm::{CpmError, Warning};

const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const RECALC: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F9);
const ADD: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::Insert);
const ADD_MAC: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
const UNDO: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
const REDO: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z);
const REDO_Y: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
const HELP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F1);
const PRINT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);
const DELETE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::Delete);

/// An XER with several projects, waiting for the user to pick one.
struct PickProject {
    xer: v6_xer::XerFile,
    path: Option<PathBuf>,
    /// Project id, short name, activity count.
    list: Vec<(u64, String, usize)>,
}

pub struct V6App {
    doc: Option<Doc>,
    view: GanttView,
    selected: Option<ActivityId>,
    undo_selected: Option<ActivityId>,
    collapsed: HashSet<WbsId>,
    show_compare: bool,
    show_checks: bool,
    message: Option<(String, bool)>,
    last_title: String,
    /// Save a PNG of the window after a few frames, then quit (for docs/tests).
    screenshot: Option<PathBuf>,
    frames: u32,
    shot_done: Arc<AtomicBool>,
    bottom: BottomTab,
    selected_resource: Option<ResourceId>,
    show_options: bool,
    show_calendars: bool,
    paper: crate::report::Paper,
    /// Help window: open, and the topic shown.
    show_help: bool,
    help_topic: usize,
    show_about: bool,
    /// Calendar shown in the Calendars window, and the date being typed.
    cal_sel: Option<v6_core::CalendarId>,
    cal_date: String,
    show_level: bool,
    thresholds: Thresholds,
    pick: Option<PickProject>,
    /// Schedule checks for (document generation, thresholds).
    checks: Option<(u64, Thresholds, Vec<v6_cpm::check::Check>)>,
    /// Typed text in the "assign predecessor / successor" boxes.
    assign: [String; 2],
    confirm_delete: Option<ActivityId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Hidden,
    Details,
    Resources,
}

/// Command-line launch options.
#[derive(Default)]
pub struct Launch {
    pub open: Option<PathBuf>,
    pub demo: bool,
    pub select: Option<String>,
    pub screenshot: Option<PathBuf>,
    pub level: bool,
    pub resources: bool,
    /// Open a window at start: "options", "level" or "checks".
    pub window: Option<String>,
    /// Project short name to open from a multi-project XER.
    pub project: Option<String>,
    /// Quick filter to apply at start (its label, e.g. "Critical").
    pub filter: Option<String>,
    /// Group by this activity code type name (or "none") at start.
    pub group: Option<String>,
    /// Set a baseline before anything else (in memory only).
    pub baseline: bool,
}

impl V6App {
    pub fn new(_cc: &eframe::CreationContext<'_>, launch: Launch) -> Self {
        let mut app = Self {
            doc: None,
            view: GanttView::default(),
            selected: None,
            undo_selected: None,
            collapsed: HashSet::new(),
            show_compare: false,
            show_checks: false,
            message: None,
            last_title: String::new(),
            screenshot: launch.screenshot,
            frames: 0,
            shot_done: Arc::new(AtomicBool::new(false)),
            bottom: BottomTab::Hidden,
            selected_resource: None,
            show_options: false,
            show_calendars: false,
            paper: Default::default(),
            show_help: false,
            help_topic: 0,
            show_about: false,
            cal_sel: None,
            cal_date: String::new(),
            show_level: false,
            thresholds: Thresholds::default(),
            pick: None,
            checks: None,
            assign: Default::default(),
            confirm_delete: None,
        };
        if let Some(p) = launch.open {
            app.open_path_project(&p, launch.project.as_deref());
        } else if launch.demo {
            app.open_sample();
        }
        if let (Some(code), Some(doc)) = (launch.select, &app.doc) {
            app.selected = doc
                .schedule
                .activities
                .iter()
                .find(|a| a.code == code)
                .map(|a| a.id);
        }
        if launch.baseline
            && let Some(doc) = app.doc.as_mut()
        {
            doc.set_baseline("launch".into());
        }
        if launch.level {
            app.level(true);
        }
        if let (Some(f), Some(doc)) = (launch.filter, app.doc.as_mut())
            && let Some(k) = QuickFilter::ALL
                .into_iter()
                .find(|k| k.label().eq_ignore_ascii_case(&f))
        {
            doc.filter.kind = k;
            doc.rebuild_rows(&app.collapsed);
        }
        if let (Some(g), Some(doc)) = (launch.group, app.doc.as_mut()) {
            doc.layout.group = if g.eq_ignore_ascii_case("none") {
                Grouping::None
            } else if g.eq_ignore_ascii_case("float path") || g.eq_ignore_ascii_case("floatpath") {
                Grouping::FloatPath
            } else {
                doc.schedule
                    .code_types
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(&g))
                    .map_or(Grouping::Wbs, |t| Grouping::Code(t.id))
            };
            doc.rebuild_rows(&app.collapsed);
        }
        match launch.window.as_deref() {
            Some("options") => app.show_options = true,
            Some("calendars") => app.show_calendars = true,
            Some("help") => app.show_help = true,
            Some("about") => app.show_about = true,
            Some("level") => app.show_level = true,
            Some("checks") => app.show_checks = true,
            _ => {}
        }
        if launch.resources {
            app.bottom = BottomTab::Resources;
            app.selected_resource = Some(105).filter(|id| {
                app.doc
                    .as_ref()
                    .is_some_and(|d| d.schedule.resource(*id).is_some())
            });
        }
        app
    }

    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else {
            return;
        };
        self.frames += 1;
        if self.shot_done.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.frames == 6 {
            let done = self.shot_done.clone();
            let ctx2 = ctx.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                egui::ScreenshotCallback::new(move |img| {
                    if let Err(e) = save_png(&path, &img) {
                        eprintln!("screenshot failed: {e}");
                    }
                    done.store(true, Ordering::SeqCst);
                    ctx2.request_repaint();
                }),
            ));
        }
        ctx.request_repaint();
    }

    fn info(&mut self, m: impl Into<String>) {
        self.message = Some((m.into(), false));
    }

    fn error(&mut self, m: impl Into<String>) {
        self.message = Some((m.into(), true));
    }

    fn set_doc(&mut self, doc: Doc) {
        self.selected = None;
        self.collapsed.clear();
        self.view = GanttView::default();
        let origin = gantt::timeline_origin(&doc);
        self.view.scroll_days =
            ((doc.schedule.project.data_date - origin).num_days() - 10).max(0) as f32;
        let c = &doc.comparison;
        let msg = if c.has_reference() {
            format!(
                "Loaded {} activities. {} of {} match the dates stored in the file.",
                doc.schedule.activities.len(),
                c.matched,
                c.compared
            )
        } else {
            format!("Loaded {} activities.", doc.schedule.activities.len())
        };
        self.doc = Some(doc);
        self.info(msg);
    }

    fn open_sample(&mut self) {
        self.set_doc(Doc::new(sample_schedule(), None, None));
    }

    fn open_dialog(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("P6 schedules (XER, XML)", &["xer", "XER", "xml", "XML"])
            .add_filter("P6 XER", &["xer", "XER"])
            .add_filter("P6 XML", &["xml", "XML"])
            .pick_file()
        {
            self.open_path(&p);
        }
    }

    fn open_path(&mut self, p: &Path) {
        self.open_path_project(p, None);
    }

    /// Open an XER. When it holds several projects, ask which one (unless
    /// `want` names one by its short name).
    fn open_path_project(&mut self, p: &Path, want: Option<&str>) {
        let parsed = std::fs::read(p)
            .map_err(|e| e.to_string())
            .and_then(|b| v6_xer::read_schedule_file(&b).map_err(|e| e.to_string()));
        let x = match parsed {
            Ok(x) => x,
            Err(e) => return self.error(format!("Could not open {}: {e}", p.display())),
        };
        let list: Vec<_> = v6_xer::project_list(&x)
            .into_iter()
            .filter(|(_, _, n)| *n > 0)
            .collect();
        let chosen = want.and_then(|w| {
            list.iter()
                .find(|(_, code, _)| code.eq_ignore_ascii_case(w))
                .map(|(id, ..)| *id)
        });
        if let Some(w) = want
            && chosen.is_none()
        {
            self.error(format!("No project \"{w}\" in {}.", p.display()));
        }
        match chosen {
            Some(id) => self.load_from(x, Some(p.to_path_buf()), id),
            None if list.len() > 1 => {
                self.pick = Some(PickProject {
                    xer: x,
                    path: Some(p.to_path_buf()),
                    list,
                });
            }
            None => match v6_xer::load_schedule(&x) {
                Ok(s) => self.set_doc(Doc::new(s, Some(x), Some(p.to_path_buf()))),
                Err(e) => self.error(format!("Could not open {}: {e}", p.display())),
            },
        }
    }

    fn load_from(&mut self, x: v6_xer::XerFile, path: Option<PathBuf>, proj: u64) {
        match v6_xer::load_project(&x, proj) {
            Ok(s) => self.set_doc(Doc::new(s, Some(x), path)),
            Err(e) => self.error(format!("Could not open project: {e}")),
        }
    }

    /// Choose another project from the open XER file.
    fn switch_project(&mut self) {
        let Some(doc) = &self.doc else { return };
        let Some(x) = &doc.xer else { return };
        let list: Vec<_> = v6_xer::project_list(x)
            .into_iter()
            .filter(|(_, _, n)| *n > 0)
            .collect();
        let x = match (doc.dirty, &doc.result) {
            // Keep unsaved edits: carry them into the file first.
            (true, Ok(r)) => {
                let mut x = x.clone();
                v6_xer::update_xer(&mut x, &doc.schedule, r);
                x
            }
            (true, Err(_)) => {
                let mut x = x.clone();
                v6_xer::update_xer_structure(&mut x, &doc.schedule);
                x
            }
            _ => x.clone(),
        };
        self.pick = Some(PickProject {
            xer: x,
            path: doc.path.clone(),
            list,
        });
    }

    fn project_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.projects_in_file)
    }

    fn pick_window(&mut self, ctx: &egui::Context) {
        let Some(pick) = &self.pick else { return };
        let mut chosen = None;
        let mut open = true;
        let current = self.doc.as_ref().map(|d| d.schedule.project.id);
        egui::Window::new("Open Project")
            .open(&mut open)
            .collapsible(false)
            .default_size([420.0, 320.0])
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} holds {} projects. Choose one to open.",
                    pick.path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "This file".into()),
                    pick.list.len()
                ));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("pick_projects")
                        .striped(true)
                        .num_columns(3)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            ui.strong("Project ID");
                            ui.strong("Activities");
                            ui.label("");
                            ui.end_row();
                            for (id, code, n) in &pick.list {
                                let t = if Some(*id) == current {
                                    RichText::new(code).strong()
                                } else {
                                    RichText::new(code)
                                };
                                ui.label(t);
                                ui.label(n.to_string());
                                if ui.button("Open").clicked() {
                                    chosen = Some(*id);
                                }
                                ui.end_row();
                            }
                        });
                });
            });
        if let Some(id) = chosen {
            let pick = self.pick.take().expect("pick");
            let dirty = self.doc.as_ref().is_some_and(|d| d.dirty);
            self.load_from(pick.xer, pick.path, id);
            if dirty && let Some(d) = self.doc.as_mut() {
                // The edits made before switching live in the file now.
                d.dirty = true;
            }
        } else if !open {
            self.pick = None;
        }
    }

    fn add_activity(&mut self) {
        let Some(doc) = self.doc.as_mut() else { return };
        let id = doc.add_activity(self.selected);
        doc.recalc(&self.collapsed);
        let code = doc.schedule.activity(id).map(|a| a.code.clone());
        self.selected = Some(id);
        self.bottom = BottomTab::Details;
        self.view.scroll_to = Some(id);
        self.info(format!(
            "Added activity {}. Name it and link it in Activity details.",
            code.unwrap_or_default()
        ));
    }

    fn delete_activity(&mut self, id: ActivityId) {
        let Some(doc) = self.doc.as_mut() else { return };
        let code = doc.schedule.activity(id).map(|a| a.code.clone());
        doc.delete_activity(id);
        doc.recalc(&self.collapsed);
        if self.selected == Some(id) {
            self.selected = None;
        }
        self.info(format!("Deleted activity {}.", code.unwrap_or_default()));
    }

    fn confirm_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.confirm_delete else {
            return;
        };
        let Some(doc) = &self.doc else { return };
        let Some(a) = doc.schedule.activity(id) else {
            self.confirm_delete = None;
            return;
        };
        let links = doc
            .schedule
            .relationships
            .iter()
            .filter(|r| r.predecessor == id || r.successor == id)
            .count();
        let label = format!("{} — {}", a.code, a.name);
        let mut answer = None;
        egui::Window::new("Delete activity")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("Delete {label}?"));
                if links > 0 {
                    ui.label(
                        RichText::new(format!("Its {links} relationships are deleted too.")).weak(),
                    );
                }
                ui.label(RichText::new("Nothing changes in the file until you save.").weak());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Delete").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(false);
                    }
                });
            });
        match answer {
            Some(true) => {
                self.confirm_delete = None;
                self.delete_activity(id);
            }
            Some(false) => self.confirm_delete = None,
            None => {}
        }
    }

    fn save(&mut self, choose: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        // A P6 XML file is never overwritten with XER: save a new .xer.
        let from_xml = doc
            .path
            .as_ref()
            .and_then(|p| p.extension())
            .is_some_and(|e| e.eq_ignore_ascii_case("xml"));
        let path = match (&doc.path, choose) {
            (Some(p), false) if !from_xml => Some(p.clone()),
            _ => {
                let name = format!(
                    "{}.xer",
                    doc.schedule.project.code.replace(['/', '\\'], "-")
                );
                let mut dialog = rfd::FileDialog::new()
                    .add_filter("P6 XER", &["xer"])
                    .set_file_name(name);
                if let Some(dir) = doc.path.as_ref().and_then(|p| p.parent()) {
                    dialog = dialog.set_directory(dir);
                }
                dialog.save_file()
            }
        };
        let Some(path) = path else { return };
        match crate::doc::write_atomic(&path, &doc.to_xer_bytes()) {
            Ok(()) => {
                doc.path = Some(path.clone());
                doc.dirty = false;
                if let Err(e) = doc.save_baseline() {
                    self.error(format!("Saved, but could not store the baseline: {e}"));
                    return;
                }
                self.info(format!("Saved {}", path.display()));
            }
            Err(e) => self.error(format!("Could not save {}: {e}", path.display())),
        }
    }

    /// Write the Gantt report as a PDF. With `print`, write it to a temporary
    /// file and open it in the system viewer, where it can be printed.
    fn export_pdf(&mut self, print: bool) {
        let Some(doc) = self.doc.as_ref() else { return };
        let today = chrono::Local::now().date_naive();
        let bytes = crate::report::gantt_pdf(doc, self.paper, today).to_bytes();
        let safe: String = doc
            .schedule
            .project
            .code
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = if print {
            Some(std::env::temp_dir().join(format!("{safe}-gantt-{}.pdf", today.format("%Y%m%d"))))
        } else {
            rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .set_file_name(format!("{safe} Gantt.pdf"))
                .save_file()
        };
        let Some(path) = path else { return };
        if let Err(e) = crate::doc::write_atomic(&path, &bytes) {
            self.error(format!("Could not write {}: {e}", path.display()));
            return;
        }
        if print {
            match open_with_system(&path) {
                Ok(()) => self.info("Opened the Gantt chart as a PDF. Print it from the viewer."),
                Err(e) => self.error(format!("Could not open {}: {e}", path.display())),
            }
        } else {
            self.info(format!("Exported {}", path.display()));
        }
    }

    /// Set (`on`) or clear the baseline and store it next to the file.
    fn set_baseline(&mut self, on: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        if on {
            let label = chrono::Local::now().format("%d-%b-%Y %H:%M").to_string();
            if !doc.set_baseline(label) {
                self.error("Schedule the project (F9) before setting a baseline.");
                return;
            }
        } else {
            doc.baseline = None;
        }
        let saved = doc.save_baseline();
        let n = doc.baseline.as_ref().map_or(0, |b| b.dates.len());
        match saved {
            Err(e) => self.error(format!("Could not store the baseline: {e}")),
            Ok(()) if on => self.info(format!(
                "Baseline set for {n} activities. The BL Var column shows finish variance in days."
            )),
            Ok(()) => self.info("Baseline cleared."),
        }
    }

    /// Undo (`redo == false`) or redo the last edit.
    fn undo(&mut self, redo: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        let done = if redo {
            doc.redo(&self.collapsed)
        } else {
            doc.undo(&self.collapsed)
        };
        if done {
            if self.selected.is_some_and(|id| doc.activity(id).is_none()) {
                self.selected = None;
            }
            self.info(if redo { "Redone." } else { "Undone." });
        }
    }

    fn recalc(&mut self) {
        if let Some(doc) = self.doc.as_mut() {
            doc.recalc(&self.collapsed);
            let msg = match &doc.result {
                Ok(r) => format!(
                    "Scheduled. Project finish {}.",
                    r.project_finish_date.format("%d-%b-%Y")
                ),
                Err(e) => format!("Cannot schedule: {e}. See Tools → Check schedule."),
            };
            self.info(msg);
        }
    }

    fn level(&mut self, on: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.levelled = on;
        doc.recalc(&self.collapsed);
        let msg = match (&doc.result, &doc.level_report) {
            (Err(e), _) => format!("Cannot schedule: {e}."),
            (Ok(_), Some(rep)) => {
                let f = |d: Option<chrono::NaiveDate>| {
                    d.map(|d| d.format("%d-%b-%Y").to_string())
                        .unwrap_or_default()
                };
                let mut m = format!("Levelled: {} activities delayed.", rep.delayed.len());
                if rep.finish_after != rep.finish_before {
                    m += &format!(
                        " Finish moved {} → {}.",
                        f(rep.finish_before),
                        f(rep.finish_after)
                    );
                }
                if !rep.unresolved.is_empty() {
                    m += &format!(" {} could not be resolved.", rep.unresolved.len());
                }
                m
            }
            (Ok(r), None) => format!(
                "Leveling cleared. Project finish {}.",
                r.project_finish_date.format("%d-%b-%Y")
            ),
        };
        self.info(msg);
        if on {
            self.bottom = BottomTab::Resources;
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        let has = self.doc.is_some();
        let sel = self.selected;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui
                    .add(egui::Button::new("Open…").shortcut_text(ui.ctx().format_shortcut(&OPEN)))
                    .clicked()
                {
                    ui.close();
                    self.open_dialog();
                }
                if ui.button("Open demo project").clicked() {
                    ui.close();
                    self.open_sample();
                }
                if ui
                    .add_enabled(
                        self.project_count() > 1,
                        egui::Button::new("Open another project in this file…"),
                    )
                    .clicked()
                {
                    ui.close();
                    self.switch_project();
                }
                ui.separator();
                if ui
                    .add_enabled(
                        has,
                        egui::Button::new("Save").shortcut_text(ui.ctx().format_shortcut(&SAVE)),
                    )
                    .clicked()
                {
                    ui.close();
                    self.save(false);
                }
                if ui
                    .add_enabled(has, egui::Button::new("Save as XER…"))
                    .clicked()
                {
                    ui.close();
                    self.save(true);
                }
                ui.separator();
                if ui
                    .add_enabled(
                        has,
                        egui::Button::new("Print…").shortcut_text(ui.ctx().format_shortcut(&PRINT)),
                    )
                    .on_hover_text("Open the Gantt chart as a PDF, ready to print")
                    .clicked()
                {
                    ui.close();
                    self.export_pdf(true);
                }
                if ui
                    .add_enabled(has, egui::Button::new("Export PDF…"))
                    .clicked()
                {
                    ui.close();
                    self.export_pdf(false);
                }
                ui.menu_button("Page size", |ui| {
                    for p in crate::report::Paper::ALL {
                        ui.radio_value(&mut self.paper, p, p.label());
                    }
                });
                ui.separator();
                if ui.button("Exit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                let (can_undo, can_redo) = self
                    .doc
                    .as_ref()
                    .map_or((false, false), |d| (d.can_undo(), d.can_redo()));
                if ui
                    .add_enabled(
                        can_undo,
                        egui::Button::new("Undo").shortcut_text(ui.ctx().format_shortcut(&UNDO)),
                    )
                    .clicked()
                {
                    ui.close();
                    self.undo(false);
                }
                if ui
                    .add_enabled(
                        can_redo,
                        egui::Button::new("Redo").shortcut_text(ui.ctx().format_shortcut(&REDO)),
                    )
                    .clicked()
                {
                    ui.close();
                    self.undo(true);
                }
                ui.separator();
                if ui
                    .add_enabled(
                        has,
                        egui::Button::new("Add activity")
                            .shortcut_text(format!("Ins / {}", ui.ctx().format_shortcut(&ADD_MAC))),
                    )
                    .clicked()
                {
                    ui.close();
                    self.add_activity();
                }
                if ui
                    .add_enabled(
                        sel.is_some(),
                        egui::Button::new("Delete activity").shortcut_text("Del"),
                    )
                    .clicked()
                {
                    ui.close();
                    self.confirm_delete = sel;
                }
                ui.separator();
                if ui
                    .add_enabled(sel.is_some(), egui::Button::new("Assign predecessors…"))
                    .clicked()
                {
                    ui.close();
                    self.bottom = BottomTab::Details;
                }
            });
            ui.menu_button("View", |ui| {
                if ui.button("Zoom in").clicked() {
                    self.view.px_per_day = (self.view.px_per_day * 1.5).min(80.0);
                }
                if ui.button("Zoom out").clicked() {
                    self.view.px_per_day = (self.view.px_per_day / 1.5).max(0.3);
                }
                ui.separator();
                ui.checkbox(&mut self.view.show_links, "Relationship lines");
                ui.checkbox(&mut self.view.show_float, "Total float bars");
                ui.checkbox(&mut self.view.show_baseline, "Baseline bars");
                ui.separator();
                ui.menu_button("Filter", |ui| {
                    if let Some(d) = self.doc.as_mut() {
                        for k in QuickFilter::ALL {
                            if ui.radio(d.filter.kind == k, k.label()).clicked() {
                                d.filter.kind = k;
                                d.rebuild_rows(&self.collapsed);
                                ui.close();
                            }
                        }
                    }
                });
                if ui.button("Expand all").clicked() {
                    ui.close();
                    self.collapsed.clear();
                    if let Some(d) = self.doc.as_mut() {
                        d.rebuild_rows(&self.collapsed);
                    }
                }
                if ui.button("Collapse to top level").clicked() {
                    ui.close();
                    if let Some(d) = self.doc.as_mut() {
                        let roots: HashSet<WbsId> = d
                            .schedule
                            .wbs
                            .iter()
                            .filter(|w| w.parent.is_none())
                            .map(|w| w.id)
                            .collect();
                        self.collapsed = d
                            .schedule
                            .wbs
                            .iter()
                            .map(|w| w.id)
                            .filter(|id| !roots.contains(id))
                            .collect();
                        self.collapsed.insert(NO_WBS);
                        d.rebuild_rows(&self.collapsed);
                    }
                }
                ui.separator();
                let res_open = self.bottom == BottomTab::Resources;
                if ui
                    .add_enabled(has, egui::Button::selectable(res_open, "Resource usage"))
                    .clicked()
                {
                    ui.close();
                    self.bottom = BottomTab::Resources;
                }
                ui.separator();
                egui::widgets::global_theme_preference_buttons(ui);
            });
            ui.menu_button("Project", |ui| {
                if ui
                    .add_enabled(has, egui::Button::new("Set baseline"))
                    .on_hover_text("Freeze today's dates to measure later changes against")
                    .clicked()
                {
                    ui.close();
                    self.set_baseline(true);
                }
                let has_bl = self.doc.as_ref().is_some_and(|d| d.baseline.is_some());
                if ui
                    .add_enabled(has_bl, egui::Button::new("Clear baseline"))
                    .clicked()
                {
                    ui.close();
                    self.set_baseline(false);
                }
                ui.separator();
                if ui
                    .add_enabled(has, egui::Button::new("Schedule options…"))
                    .clicked()
                {
                    ui.close();
                    self.show_options = true;
                }
                if ui
                    .add_enabled(has, egui::Button::new("Calendars…"))
                    .clicked()
                {
                    ui.close();
                    self.show_calendars = true;
                }
                if ui
                    .add_enabled(has, egui::Button::new("Leveling options…"))
                    .clicked()
                {
                    ui.close();
                    self.show_level = true;
                }
                ui.separator();
                if ui
                    .add_enabled(
                        self.project_count() > 1,
                        egui::Button::new("Projects in this file…"),
                    )
                    .clicked()
                {
                    ui.close();
                    self.switch_project();
                }
            });
            ui.menu_button("Tools", |ui| {
                if ui
                    .add_enabled(has, egui::Button::new("Schedule…").shortcut_text("F9"))
                    .clicked()
                {
                    ui.close();
                    self.recalc();
                }
                if ui
                    .add_enabled(has, egui::Button::new("Level resources"))
                    .clicked()
                {
                    ui.close();
                    self.level(true);
                }
                let levelled = self.doc.as_ref().is_some_and(|d| d.levelled);
                if ui
                    .add_enabled(levelled, egui::Button::new("Remove leveling"))
                    .clicked()
                {
                    ui.close();
                    self.level(false);
                }
                ui.separator();
                if ui
                    .add_enabled(has, egui::Button::new("Check schedule…"))
                    .clicked()
                {
                    ui.close();
                    self.show_checks = true;
                }
                if ui
                    .add_enabled(has, egui::Button::new("Compare with P6 dates…"))
                    .clicked()
                {
                    ui.close();
                    self.show_compare = true;
                }
            });
            ui.menu_button("Help", |ui| {
                if ui
                    .add(egui::Button::new("Verano 6 Help").shortcut_text("F1"))
                    .clicked()
                {
                    ui.close();
                    self.show_help = true;
                }
                if ui.button("Getting started").clicked() {
                    ui.close();
                    self.help_topic = 0;
                    self.show_help = true;
                }
                if ui.button("Keyboard shortcuts").clicked() {
                    ui.close();
                    self.help_topic = crate::help::TOPICS
                        .iter()
                        .position(|t| t.title == "Keyboard shortcuts")
                        .unwrap_or(0);
                    self.show_help = true;
                }
                ui.separator();
                if ui.button("Website").clicked() {
                    ui.close();
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(crate::help::WEBSITE));
                }
                if ui.button("Report a problem…").clicked() {
                    ui.close();
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(crate::help::ISSUES));
                }
                ui.separator();
                if ui.button("About Verano 6").clicked() {
                    ui.close();
                    self.show_about = true;
                }
            });
        });
    }

    /// P6-style "Filter:" bar above the activity table.
    fn filter_bar(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.doc.as_mut() else { return };
        let before = (doc.filter.clone(), doc.layout);
        ui.horizontal(|ui| {
            ui.label("Group by:");
            let group_label = |g: Grouping| match g {
                Grouping::Wbs => "WBS".to_string(),
                Grouping::None => "No grouping".to_string(),
                Grouping::FloatPath => "Float path".to_string(),
                Grouping::Code(t) => doc
                    .schedule
                    .code_types
                    .iter()
                    .find(|c| c.id == t)
                    .map_or("Code".into(), |c| c.name.clone()),
            };
            let current = group_label(doc.layout.group);
            let mut group = doc.layout.group;
            egui::ComboBox::from_id_salt("group_by")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut group, Grouping::Wbs, "WBS");
                    for t in &doc.schedule.code_types {
                        ui.selectable_value(&mut group, Grouping::Code(t.id), &t.name);
                    }
                    ui.selectable_value(&mut group, Grouping::FloatPath, "Float path")
                        .on_hover_text("Multiple float paths, most critical first (Project → Schedule options)");
                    ui.selectable_value(&mut group, Grouping::None, "No grouping");
                });
            doc.layout.group = group;
            ui.label("Sort by:");
            egui::ComboBox::from_id_salt("sort_by")
                .selected_text(doc.layout.sort.label())
                .show_ui(ui, |ui| {
                    for k in SortKey::ALL {
                        ui.selectable_value(&mut doc.layout.sort, k, k.label());
                    }
                });
            let arrow = if doc.layout.descending { "⬇" } else { "⬆" };
            if ui
                .small_button(arrow)
                .on_hover_text("Ascending or descending")
                .clicked()
            {
                doc.layout.descending = !doc.layout.descending;
            }
            ui.separator();
            ui.label("Filter:");
            egui::ComboBox::from_id_salt("quick_filter")
                .selected_text(doc.filter.kind.label())
                .show_ui(ui, |ui| {
                    for k in QuickFilter::ALL {
                        ui.selectable_value(&mut doc.filter.kind, k, k.label());
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut doc.filter.text)
                    .hint_text("Find activity ID or name")
                    .desired_width(220.0),
            );
            if doc.filter.is_active() {
                if ui.small_button("Clear").clicked() {
                    doc.filter = Default::default();
                }
                ui.label(
                    RichText::new(format!(
                        "{} of {} activities",
                        doc.shown,
                        doc.schedule.activities.len()
                    ))
                    .weak(),
                );
            }
        });
        if (doc.filter.clone(), doc.layout) != before {
            doc.rebuild_rows(&self.collapsed);
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .button("📂 Open")
                .on_hover_text("Open a P6 XER or XML file (⌘O / Ctrl+O)")
                .clicked()
            {
                self.open_dialog();
            }
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("💾 Save"))
                .on_hover_text("Save changes into the XER file (⌘S / Ctrl+S)")
                .clicked()
            {
                self.save(false);
            }
            ui.separator();
            let (can_undo, can_redo) = self
                .doc
                .as_ref()
                .map_or((false, false), |d| (d.can_undo(), d.can_redo()));
            if ui
                .add_enabled(can_undo, egui::Button::new("↶ Undo"))
                .on_hover_text("Undo the last edit")
                .clicked()
            {
                self.undo(false);
            }
            if ui
                .add_enabled(can_redo, egui::Button::new("↷ Redo"))
                .on_hover_text("Redo")
                .clicked()
            {
                self.undo(true);
            }
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("➕ Add"))
                .on_hover_text("Add an activity (Insert)")
                .clicked()
            {
                self.add_activity();
            }
            if ui
                .add_enabled(self.selected.is_some(), egui::Button::new("🗑 Delete"))
                .on_hover_text("Delete the selected activity (Delete)")
                .clicked()
            {
                self.confirm_delete = self.selected;
            }
            ui.separator();
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("▶ Schedule (F9)"))
                .on_hover_text("Calculate dates, float and the critical path")
                .clicked()
            {
                self.recalc();
            }
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("⚖ Compare with P6"))
                .on_hover_text("Compare V6's dates with the ones P6 stored in the file")
                .clicked()
            {
                self.show_compare = true;
            }
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("✔ Checks"))
                .on_hover_text("Run schedule health checks")
                .clicked()
            {
                self.show_checks = true;
            }
            ui.separator();
            let has = self.doc.is_some();
            let levelled = self.doc.as_ref().is_some_and(|d| d.levelled);
            let level_btn = egui::Button::selectable(levelled, "▤ Level resources");
            if ui
                .add_enabled(has, level_btn)
                .on_hover_text("Delay activities so no resource goes over its limit")
                .clicked()
            {
                self.level(!levelled);
            }
            let res_open = self.bottom == BottomTab::Resources;
            if ui
                .add_enabled(has, egui::Button::selectable(res_open, "Resource usage"))
                .clicked()
            {
                self.bottom = if res_open {
                    BottomTab::Hidden
                } else {
                    BottomTab::Resources
                };
            }
            ui.separator();
            if ui
                .button("Zoom −")
                .on_hover_text("Zoom out (Ctrl + scroll)")
                .clicked()
            {
                self.view.px_per_day = (self.view.px_per_day / 1.5).max(0.3);
            }
            if ui
                .button("Zoom +")
                .on_hover_text("Zoom in (Ctrl + scroll)")
                .clicked()
            {
                self.view.px_per_day = (self.view.px_per_day * 1.5).min(80.0);
            }
            if let Some((m, is_err)) = &self.message {
                ui.separator();
                let t = RichText::new(m);
                ui.label(if *is_err {
                    t.color(ui.visuals().error_fg_color)
                } else {
                    t.weak()
                });
            }
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else {
            ui.label(RichText::new("No project open").weak());
            return;
        };
        let p = &doc.schedule.project;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&p.name).strong());
            ui.separator();
            ui.label(format!("Data date {}", p.data_date.format("%d-%b-%Y")));
            ui.separator();
            ui.label(format!("{} activities", doc.schedule.activities.len()));
            match &doc.result {
                Ok(r) => {
                    ui.separator();
                    ui.label(format!(
                        "Finish {}",
                        r.project_finish_date.format("%d-%b-%Y")
                    ));
                    ui.separator();
                    ui.label(format!("{} critical", r.critical_count()));
                    let neg = r
                        .warnings
                        .iter()
                        .filter(|w| matches!(w, Warning::NegativeFloat(..)))
                        .count();
                    if neg > 0 {
                        ui.separator();
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            format!("{neg} with negative float"),
                        );
                    }
                }
                Err(e) => {
                    ui.separator();
                    ui.colored_label(ui.visuals().error_fg_color, e.to_string());
                }
            }
            if doc.levelled {
                ui.separator();
                ui.label(RichText::new("Levelled").strong());
            }
            if !doc.schedule.resources.is_empty() {
                ui.separator();
                // One overload per resource and day.
                let days = doc.overloads.len();
                if days == 0 {
                    ui.label("No resource overloads");
                } else {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("{days} resource-days over limit"),
                    );
                }
            }
            if doc.comparison.has_reference() {
                ui.separator();
                ui.label(format!(
                    "Matches file dates {}/{}",
                    doc.comparison.matched, doc.comparison.compared
                ));
            }
        });
    }

    fn details(&mut self, ui: &mut egui::Ui) {
        let (Some(doc), Some(sel)) = (self.doc.as_mut(), self.selected) else {
            return;
        };
        let Some(idx) = doc.schedule.activities.iter().position(|a| a.id == sel) else {
            return;
        };
        let mut changed = false;
        let mut jump = None;
        let mut remove = None;
        let mut add = None;
        let data_date = doc.schedule.project.data_date;
        let res = doc
            .result
            .as_ref()
            .ok()
            .and_then(|r| r.activities.get(&sel))
            .cloned();

        egui::ScrollArea::vertical()
            .id_salt("details")
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(430.0);
                        let hpd = doc
                            .schedule
                            .calendar_for(&doc.schedule.activities[idx])
                            .hours_per_day;
                        let exact = doc
                            .schedule
                            .exact_duration_hours(&doc.schedule.activities[idx]);
                        let a = &mut doc.schedule.activities[idx];
                        let durations = &mut doc.schedule.hours.durations;
                        ui.heading(&a.code);
                        egui::Grid::new("act_fields")
                            .num_columns(2)
                            .spacing([12.0, 4.0])
                            .show(ui, |ui| {
                                ui.label("Activity ID");
                                changed |= ui
                                    .add(
                                        egui::TextEdit::singleline(&mut a.code)
                                            .desired_width(140.0),
                                    )
                                    .changed();
                                ui.end_row();
                                ui.label("Name");
                                changed |= ui
                                    .add(
                                        egui::TextEdit::singleline(&mut a.name)
                                            .desired_width(260.0),
                                    )
                                    .changed();
                                ui.end_row();
                                ui.label("Type");
                                let before = a.kind;
                                egui::ComboBox::from_id_salt("act_kind")
                                    .selected_text(a.kind.label())
                                    .show_ui(ui, |ui| {
                                        for k in ActivityKind::ALL {
                                            ui.selectable_value(&mut a.kind, k, k.label());
                                        }
                                    });
                                if a.kind != before {
                                    if a.kind.is_milestone() && a.status == Status::NotStarted {
                                        a.duration_days = 0;
                                        a.remaining_days = 0;
                                    }
                                    changed = true;
                                }
                                ui.end_row();
                                ui.label("Status");
                                ui.label(a.status.label());
                                ui.end_row();
                                if !doc.schedule.calendars.is_empty() {
                                    ui.label("Calendar");
                                    let cals = &doc.schedule.calendars;
                                    let current = a
                                        .calendar
                                        .or(doc.schedule.project.default_calendar)
                                        .and_then(|c| cals.iter().find(|k| k.id == c))
                                        .map_or("—", |c| c.name.as_str());
                                    egui::ComboBox::from_id_salt("act_cal")
                                        .selected_text(current)
                                        .show_ui(ui, |ui| {
                                            for c in cals {
                                                if ui
                                                    .selectable_label(
                                                        a.calendar == Some(c.id),
                                                        &c.name,
                                                    )
                                                    .clicked()
                                                    && a.calendar != Some(c.id)
                                                {
                                                    a.calendar = Some(c.id);
                                                    changed = true;
                                                }
                                            }
                                        });
                                    ui.end_row();
                                }
                                ui.label("Original duration");
                                let enabled =
                                    !a.kind.is_milestone() && a.status == Status::NotStarted;
                                // Days, with part days kept as exact hours.
                                let (mut orig, mut rem) = match exact {
                                    Some((o, r)) => (o / hpd, r / hpd),
                                    None => (a.duration_days as f64, a.remaining_days as f64),
                                };
                                fn days_value(v: &mut f64) -> egui::DragValue<'_> {
                                    egui::DragValue::new(v)
                                        .range(0.0..=100_000.0)
                                        .speed(0.25)
                                        .min_decimals(0)
                                        .max_decimals(2)
                                        .suffix(" d")
                                }
                                let r = ui
                                    .add_enabled(enabled, days_value(&mut orig))
                                    .on_hover_text("Part days such as 1.5 are scheduled in hours");
                                let r_rem = if a.status == Status::InProgress {
                                    ui.end_row();
                                    ui.label("Remaining duration");
                                    Some(ui.add(days_value(&mut rem)))
                                } else {
                                    None
                                };
                                let orig_changed = r.changed();
                                if orig_changed || r_rem.is_some_and(|r| r.changed()) {
                                    if orig_changed && a.status == Status::NotStarted {
                                        rem = orig;
                                    }
                                    let (od, oh) = v6_core::split_days(orig, hpd);
                                    let (rd, rh) = v6_core::split_days(rem, hpd);
                                    a.duration_days = od;
                                    a.remaining_days = rd;
                                    if oh.is_some() || rh.is_some() {
                                        durations.insert(
                                            a.id,
                                            (
                                                oh.unwrap_or(od as f64 * hpd),
                                                rh.unwrap_or(rd as f64 * hpd),
                                            ),
                                        );
                                    } else {
                                        durations.remove(&a.id);
                                    }
                                    changed = true;
                                }
                                ui.end_row();
                                for asg in doc
                                    .schedule
                                    .assignments
                                    .iter_mut()
                                    .filter(|x| x.activity == sel)
                                {
                                    let name = doc
                                        .schedule
                                        .resources
                                        .iter()
                                        .find(|r| r.id == asg.resource)
                                        .map(|r| format!("{} {}", r.code, r.name))
                                        .unwrap_or_else(|| asg.resource.to_string());
                                    ui.label(name);
                                    changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut asg.units_per_day)
                                                .range(0.0..=10_000.0)
                                                .speed(0.1)
                                                .suffix(" /day"),
                                        )
                                        .changed();
                                    ui.end_row();
                                }
                                changed |= constraint_rows(ui, sel, a, data_date);
                                for (label, date) in [
                                    ("Expected finish", a.expected_finish),
                                    ("Suspended", a.suspend),
                                    ("Resumes", a.resume),
                                ] {
                                    if let Some(d) = date {
                                        ui.label(label);
                                        ui.label(d.format("%d-%b-%Y").to_string());
                                        ui.end_row();
                                    }
                                }
                            });
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        ui.strong("Dates");
                        if let Some(r) = &res {
                            let a = &doc.schedule.activities[idx];
                            let cal = doc.schedule.calendar_for(a);
                            egui::Grid::new("act_dates")
                                .num_columns(2)
                                .spacing([12.0, 4.0])
                                .show(ui, |ui| {
                                    let f =
                                        |d: chrono::NaiveDate| d.format("%a %d-%b-%Y").to_string();
                                    ui.label("Start");
                                    ui.label(f(r.start));
                                    ui.end_row();
                                    ui.label("Finish");
                                    ui.label(f(r.finish));
                                    ui.end_row();
                                    ui.label("Late start");
                                    ui.label(f(r.late_start_date));
                                    ui.end_row();
                                    ui.label("Late finish");
                                    ui.label(f(r.late_finish_date));
                                    ui.end_row();
                                    ui.label("Total float");
                                    ui.label(
                                        r.total_float_exact
                                            .map(|v| format!("{} d", crate::doc::days_text(v)))
                                            .unwrap_or("—".into()),
                                    );
                                    ui.end_row();
                                    if let Some((p, k)) = doc.float_path(a.id) {
                                        ui.label("Float path");
                                        ui.label(format!("{p} (order {k})"));
                                        ui.end_row();
                                    }
                                    ui.label("Free float");
                                    ui.label(
                                        r.free_float
                                            .map(|v| format!("{v} d"))
                                            .unwrap_or("—".into()),
                                    );
                                    ui.end_row();
                                    ui.label("Calendar");
                                    ui.label(&cal.name);
                                    ui.end_row();
                                    if let Some(x) = doc.schedule.external.get(&a.id) {
                                        let off = if doc.schedule.options.ignore_external {
                                            " (ignored)"
                                        } else {
                                            ""
                                        };
                                        let tip = "Set by a link to another project";
                                        if let Some(d) = x.early_start {
                                            ui.label("External early start").on_hover_text(tip);
                                            ui.label(format!("{}{off}", f(d)));
                                            ui.end_row();
                                        }
                                        if let Some(d) = x.late_finish {
                                            ui.label("External late finish").on_hover_text(tip);
                                            ui.label(format!("{}{off}", f(d)));
                                            ui.end_row();
                                        }
                                    }
                                    if let Some(rf) = &a.reference {
                                        ui.label("P6 start / finish");
                                        let g = |d: Option<chrono::NaiveDate>| {
                                            d.map(|d| d.format("%d-%b-%y").to_string())
                                                .unwrap_or("—".into())
                                        };
                                        ui.label(format!(
                                            "{} / {}",
                                            g(rf.early_start),
                                            g(rf.early_finish)
                                        ));
                                        ui.end_row();
                                    }
                                });
                        }
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        let gaps: Vec<Option<i64>> = doc
                            .result
                            .as_ref()
                            .ok()
                            .map(|r| r.relationship_gaps.clone())
                            .unwrap_or_default();
                        for (slot, (title, is_pred)) in
                            [("Predecessors", true), ("Successors", false)]
                                .into_iter()
                                .enumerate()
                        {
                            ui.strong(title);
                            egui::Grid::new(title)
                                .striped(true)
                                .num_columns(6)
                                .spacing([10.0, 2.0])
                                .show(ui, |ui| {
                                    let sch = &mut doc.schedule;
                                    for ri in 0..sch.relationships.len() {
                                        let rel = &sch.relationships[ri];
                                        let other = if is_pred && rel.successor == sel {
                                            rel.predecessor
                                        } else if !is_pred && rel.predecessor == sel {
                                            rel.successor
                                        } else {
                                            continue;
                                        };
                                        let Some(o) = sch.activities.iter().find(|a| a.id == other)
                                        else {
                                            continue;
                                        };
                                        if ui.link(&o.code).clicked() {
                                            jump = Some(other);
                                        }
                                        ui.label(&o.name);
                                        let rel = &mut sch.relationships[ri];
                                        let before = (rel.kind, rel.lag_days);
                                        egui::ComboBox::from_id_salt(("rel_kind", ri))
                                            .width(48.0)
                                            .selected_text(rel.kind.code())
                                            .show_ui(ui, |ui| {
                                                for k in RelType::ALL {
                                                    ui.selectable_value(&mut rel.kind, k, k.code());
                                                }
                                            });
                                        ui.add(
                                            egui::DragValue::new(&mut rel.lag_days)
                                                .range(-10_000..=10_000)
                                                .suffix(" d"),
                                        )
                                        .on_hover_text("Lag");
                                        changed |= (rel.kind, rel.lag_days) != before;
                                        match gaps.get(ri).copied().flatten() {
                                            Some(0) => ui.label(RichText::new("driving").strong()),
                                            Some(g) => {
                                                ui.label(RichText::new(format!("gap {g}d")).weak())
                                            }
                                            None => ui.label(""),
                                        };
                                        if ui
                                            .small_button("🗑")
                                            .on_hover_text("Remove this relationship")
                                            .clicked()
                                        {
                                            remove = Some(ri);
                                        }
                                        ui.end_row();
                                    }
                                    // Links to other projects: shown, kept, not edited.
                                    for l in sch
                                        .external_links
                                        .iter()
                                        .filter(|l| l.activity == sel && l.from_other == is_pred)
                                    {
                                        let code = if l.other_code.is_empty() {
                                            "?"
                                        } else {
                                            &l.other_code
                                        };
                                        ui.label(RichText::new(code).italics());
                                        let project = if l.other_project.is_empty() {
                                            "another project".to_string()
                                        } else {
                                            l.other_project.clone()
                                        };
                                        ui.label(format!("{}  ({project})", l.other_name))
                                            .on_hover_text(
                                                "In another project. V6 keeps this link in the \
                                                 file; its effect shows as this activity's \
                                                 external dates.",
                                            );
                                        ui.label(l.kind.code());
                                        ui.label(format!("{} d", l.lag_days));
                                        ui.label(RichText::new("other project").weak());
                                        ui.label("");
                                        ui.end_row();
                                    }
                                });
                            // Assign: type an activity ID or part of a name.
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.assign[slot])
                                        .hint_text(if is_pred {
                                            "Assign predecessor…"
                                        } else {
                                            "Assign successor…"
                                        })
                                        .desired_width(180.0),
                                );
                            });
                            let q = self.assign[slot].trim().to_lowercase();
                            if !q.is_empty() {
                                let mut n = 0;
                                for o in &doc.schedule.activities {
                                    if o.id == sel
                                        || !(o.code.to_lowercase().contains(&q)
                                            || o.name.to_lowercase().contains(&q))
                                    {
                                        continue;
                                    }
                                    let linked = doc.schedule.relationships.iter().any(|r| {
                                        (r.predecessor == o.id && r.successor == sel)
                                            || (r.predecessor == sel && r.successor == o.id)
                                    });
                                    if ui
                                        .add_enabled(
                                            !linked,
                                            egui::Button::new(format!("{}  {}", o.code, o.name))
                                                .small(),
                                        )
                                        .clicked()
                                    {
                                        add = Some(if is_pred { (o.id, sel) } else { (sel, o.id) });
                                        self.assign[slot].clear();
                                    }
                                    n += 1;
                                    if n == 6 {
                                        ui.label(RichText::new("…type more to narrow").weak());
                                        break;
                                    }
                                }
                                if n == 0 {
                                    ui.label(RichText::new("No matching activity").weak());
                                }
                            }
                            ui.add_space(6.0);
                        }
                    });
                });
            });

        if let Some(ri) = remove {
            doc.schedule.relationships.remove(ri);
            changed = true;
        }
        let mut looped = false;
        if let Some((p, q)) = add {
            doc.schedule.relationships.push(Relationship {
                predecessor: p,
                successor: q,
                kind: RelType::FinishToStart,
                lag_days: 0,
            });
            if v6_cpm::schedule(&doc.schedule).is_err_and(|e| matches!(e, CpmError::Loop(_))) {
                doc.schedule.relationships.pop();
                looped = true;
            } else {
                changed = true;
            }
        }
        if changed {
            doc.dirty = true;
            doc.recalc(&self.collapsed);
        }
        if let Some(j) = jump {
            self.selected = Some(j);
            self.view.scroll_to = Some(j);
        }
        if looped {
            self.error("That relationship would make a loop, so it was not added.");
        }
    }

    fn compare_window(&mut self, ctx: &egui::Context) {
        let Some(doc) = &self.doc else { return };
        let mut open = self.show_compare;
        let mut jump = None;
        egui::Window::new("Compare with P6 dates").open(&mut open).default_size([640.0, 420.0]).show(ctx, |ui| {
            let c = &doc.comparison;
            if !c.has_reference() {
                ui.label("This schedule has no dates from P6 to compare against.");
                ui.label(RichText::new("Open an XER exported from P6: it stores P6's calculated dates for every activity, and V6 checks its own results against them.").weak());
                return;
            }
            let pct = 100.0 * c.matched as f64 / c.compared as f64;
            ui.heading(format!("{} of {} activities match P6 ({pct:.1}%)", c.matched, c.compared));
            ui.label(RichText::new("Completed activities are skipped. Dates are compared by day; float in working days.").weak());
            ui.separator();
            if c.mismatches.is_empty() {
                ui.label("No differences.");
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("mismatches").striped(true).num_columns(5).spacing([14.0, 3.0]).show(ui, |ui| {
                    for h in ["Activity", "Name", "Field", "V6", "P6"] {
                        ui.strong(h);
                    }
                    ui.end_row();
                    for m in c.mismatches.iter().take(2000) {
                        let a = doc.activity(m.activity);
                        if ui.link(a.map(|a| a.code.as_str()).unwrap_or("?")).clicked() {
                            jump = Some(m.activity);
                        }
                        ui.label(a.map(|a| a.name.as_str()).unwrap_or(""));
                        ui.label(m.field.label());
                        ui.label(&m.v6);
                        ui.label(&m.reference);
                        ui.end_row();
                    }
                });
            });
        });
        self.show_compare = open;
        if jump.is_some() {
            self.selected = jump;
        }
    }

    fn checks_window(&mut self, ctx: &egui::Context) {
        let Some(doc) = &self.doc else { return };
        if !self.show_checks {
            return;
        }
        // Run the checks only when the schedule or the thresholds change.
        if let Ok(r) = &doc.result
            && self
                .checks
                .as_ref()
                .is_none_or(|(g, t, _)| *g != doc.generation || *t != self.thresholds)
        {
            self.checks = Some((
                doc.generation,
                self.thresholds,
                check_schedule(&doc.schedule, r, self.thresholds),
            ));
        }
        let mut open = self.show_checks;
        let mut jump = None;
        egui::Window::new("Check schedule").open(&mut open).default_size([640.0, 520.0]).show(ctx, |ui| {
            let code = |id: ActivityId| doc.activity(id).map(|a| a.code.clone()).unwrap_or_else(|| id.to_string());
            match &doc.result {
                Err(CpmError::Loop(ids)) => {
                    ui.colored_label(ui.visuals().error_fg_color, "The relationships form a loop, so the schedule cannot be calculated.");
                    ui.label("Activities caught in or after the loop:");
                    ui.horizontal_wrapped(|ui| {
                        for &id in ids.iter().take(200) {
                            if ui.link(code(id)).clicked() {
                                jump = Some(id);
                            }
                        }
                    });
                }
                Ok(r) => {
                    let checks = self.checks.as_ref().map(|(.., c)| c.as_slice()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label("Long when over (working days):");
                        ui.label("duration");
                        ui.add(egui::DragValue::new(&mut self.thresholds.long_duration).range(1..=9999));
                        ui.label("lag");
                        ui.add(egui::DragValue::new(&mut self.thresholds.long_lag).range(1..=9999));
                        ui.label("float");
                        ui.add(egui::DragValue::new(&mut self.thresholds.large_float).range(1..=9999));
                    });
                    egui::Grid::new("check_grid").striped(true).num_columns(5).spacing([14.0, 4.0]).show(ui, |ui| {
                        ui.strong("Check");
                        ui.strong("Failing");
                        ui.strong("Share");
                        ui.strong("Target");
                        ui.strong("");
                        ui.end_row();
                        for c in checks {
                            ui.label(c.name).on_hover_text(&c.description);
                            let unit = match c.subject {
                                Subject::Activities => "activities",
                                Subject::Relationships => "links",
                            };
                            ui.label(format!("{} of {} {unit}", c.failed_count(), c.checked));
                            let share = match c.target {
                                Target::AtLeast(_) => 100.0 - c.percent(),
                                Target::AtMost(_) => c.percent(),
                            };
                            ui.label(format!("{share:.1}%"));
                            ui.label(match c.target {
                                Target::AtMost(t) => format!("≤ {t:.0}%"),
                                Target::AtLeast(t) => format!("≥ {t:.0}% finish-to-start"),
                            });
                            if c.passed() {
                                ui.colored_label(egui::Color32::from_rgb(60, 160, 90), "Pass");
                            } else {
                                ui.menu_button(RichText::new("Fail").color(ui.visuals().error_fg_color), |ui| {
                                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                        for &id in c.failing.iter().take(500) {
                                            let name = doc.activity(id).map(|a| a.name.as_str()).unwrap_or("");
                                            if ui.button(format!("{}  {name}", code(id))).clicked() {
                                                jump = Some(id);
                                                ui.close();
                                            }
                                        }
                                    });
                                });
                            }
                            ui.end_row();
                        }
                    });
                    ui.separator();
                    let count = |f: fn(&Warning) -> bool| r.warnings.iter().filter(|w| f(w)).count();
                    ui.label(format!(
                        "Open starts: {}   Open finishes: {}   Negative float: {}   Other: {}",
                        count(|w| matches!(w, Warning::OpenStart(_))),
                        count(|w| matches!(w, Warning::OpenFinish(_))),
                        count(|w| matches!(w, Warning::NegativeFloat(..))),
                        count(|w| matches!(w, Warning::Unsupported(..) | Warning::MissingActivity { .. })),
                    ));
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for w in r.warnings.iter().take(2000) {
                            ui.horizontal(|ui| {
                                let (id, text) = match w {
                                    Warning::OpenStart(id) => (Some(*id), "has no predecessor".to_string()),
                                    Warning::OpenFinish(id) => (Some(*id), "has no successor".to_string()),
                                    Warning::NegativeFloat(id, tf) => (Some(*id), format!("has negative float ({tf} d)")),
                                    Warning::Unsupported(id, why) => (Some(*id), why.to_string()),
                                    Warning::MissingActivity { predecessor, successor } => {
                                        (None, format!("relationship {predecessor} → {successor} points to a missing activity"))
                                    }
                                };
                                if let Some(id) = id
                                    && ui.link(code(id)).clicked() {
                                        jump = Some(id);
                                    }
                                ui.label(text);
                            });
                        }
                    });
                }
            }
        });
        self.show_checks = open;
        if jump.is_some() {
            self.selected = jump;
        }
    }

    fn options_window(&mut self, ctx: &egui::Context) {
        let selected = self.selected;
        let Some(doc) = self.doc.as_mut() else { return };
        let mut open = self.show_options;
        let mut changed = false;
        egui::Window::new("Schedule options")
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                let o = &mut doc.schedule.options;
                egui::Grid::new("sched_opts")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Progressed activities use");
                        egui::ComboBox::from_id_salt("progress")
                            .selected_text(o.progress.label())
                            .show_ui(ui, |ui| {
                                for k in ProgressLogic::ALL {
                                    changed |=
                                        ui.selectable_value(&mut o.progress, k, k.label()).changed();
                                }
                            });
                        ui.end_row();

                        ui.label("Critical activities");
                        let mut longest = o.critical == CriticalBy::LongestPath;
                        let mut limit = match o.critical {
                            CriticalBy::TotalFloat(l) => l,
                            CriticalBy::LongestPath => 0.0,
                        };
                        ui.horizontal(|ui| {
                            changed |= ui.radio_value(&mut longest, false, "Total float ≤").changed();
                            changed |= ui
                                .add_enabled(
                                    !longest,
                                    egui::DragValue::new(&mut limit)
                                        .speed(0.5)
                                        .range(-999.0..=999.0)
                                        .suffix(" d"),
                                )
                                .changed();
                            changed |= ui.radio_value(&mut longest, true, "Longest path").changed();
                        });
                        o.critical = if longest {
                            CriticalBy::LongestPath
                        } else {
                            CriticalBy::TotalFloat(limit)
                        };
                        ui.end_row();

                        ui.label("Total float is");
                        egui::ComboBox::from_id_salt("float")
                            .selected_text(o.float.label())
                            .show_ui(ui, |ui| {
                                for k in FloatKind::ALL {
                                    changed |= ui.selectable_value(&mut o.float, k, k.label()).changed();
                                }
                            });
                        ui.end_row();

                        ui.label("Calendar for lags");
                        egui::ComboBox::from_id_salt("lagcal")
                            .selected_text(o.lag_calendar.label())
                            .show_ui(ui, |ui| {
                                for k in LagCalendar::ALL {
                                    changed |= ui
                                        .selectable_value(&mut o.lag_calendar, k, k.label())
                                        .changed();
                                }
                            });
                        ui.end_row();

                        ui.label("Start-to-start lag from");
                        ui.horizontal(|ui| {
                            changed |= ui
                                .radio_value(&mut o.ss_lag_from_early_start, false, "Actual start")
                                .changed();
                            changed |= ui
                                .radio_value(&mut o.ss_lag_from_early_start, true, "Early start")
                                .changed();
                        });
                        ui.end_row();

                        ui.label("Must finish by");
                        ui.horizontal(|ui| {
                            let p = &mut doc.schedule.project;
                            let mut on = p.must_finish_by.is_some();
                            if ui.checkbox(&mut on, "").changed() {
                                p.must_finish_by =
                                    on.then_some(p.must_finish_by.unwrap_or(p.data_date));
                                changed = true;
                            }
                            if let Some(d) = p.must_finish_by.as_mut() {
                                let id = ui.make_persistent_id("mfb_text");
                                let mut text = ui
                                    .data_mut(|m| m.get_temp::<String>(id))
                                    .unwrap_or_else(|| d.format("%Y-%m-%d").to_string());
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut text)
                                        .desired_width(90.0)
                                        .hint_text("YYYY-MM-DD"),
                                );
                                if r.changed() {
                                    if let Ok(nd) =
                                        chrono::NaiveDate::parse_from_str(&text, "%Y-%m-%d")
                                    {
                                        *d = nd;
                                        changed = true;
                                    }
                                    ui.data_mut(|m| m.insert_temp(id, text));
                                } else if !r.has_focus() {
                                    ui.data_mut(|m| m.remove::<String>(id));
                                }
                            } else {
                                ui.label(
                                    RichText::new("off: late dates come from the calculated finish")
                                        .weak(),
                                );
                            }
                        });
                        ui.end_row();
                    });
                let o = &mut doc.schedule.options;
                ui.add_space(4.0);
                changed |= ui
                    .checkbox(&mut o.open_ended_critical, "Make open-ended activities critical")
                    .changed();
                changed |= ui
                    .checkbox(&mut o.use_expected_finish, "Use expected finish dates")
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut o.ignore_external,
                        "Ignore relationships to and from other projects",
                    )
                    .on_hover_text(
                        "Links to other projects set external early start and late finish \
                         dates; ignored, they no longer hold activities back",
                    )
                    .changed();
                ui.add_space(6.0);
                ui.strong("Multiple float paths");
                let fp = &mut o.float_paths;
                changed |= ui
                    .checkbox(&mut fp.enabled, "Calculate float paths and save them with the project")
                    .on_hover_text("Group by → Float path shows them at any time")
                    .changed();
                ui.horizontal(|ui| {
                    ui.label("Most critical path by");
                    changed |= ui.radio_value(&mut fp.by_total_float, true, "Total float").changed();
                    changed |= ui.radio_value(&mut fp.by_total_float, false, "Free float").changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Number of paths");
                    changed |= ui
                        .add(egui::DragValue::new(&mut fp.max_paths).range(0..=10_000))
                        .changed();
                    ui.label(RichText::new("0 = all").weak());
                });
                ui.horizontal(|ui| {
                    ui.label("Ending with");
                    let end = fp
                        .end
                        .and_then(|e| doc.schedule.activities.iter().find(|a| a.id == e));
                    ui.label(match end {
                        Some(a) => RichText::new(format!("{} {}", a.code, a.name)),
                        None => RichText::new("the project's last activity").weak(),
                    });
                    if ui
                        .add_enabled(selected.is_some(), egui::Button::new("Use selected"))
                        .clicked()
                    {
                        fp.end = selected;
                        changed = true;
                    }
                    if fp.end.is_some() && ui.button("Clear").clicked() {
                        fp.end = None;
                        changed = true;
                    }
                });
                ui.add_space(6.0);
                if ui.button("Defaults").clicked() {
                    *o = Default::default();
                    changed = true;
                }
                ui.label(
                    RichText::new(
                        "Saved with the project. Files from P6 open with the options they were exported with.",
                    )
                    .weak()
                    .small(),
                );
            });
        self.show_options = open;
        if changed {
            if let Some(doc) = self.doc.as_mut() {
                doc.dirty = true;
            }
            self.recalc();
        }
    }

    /// Project → Calendars: edit work weeks, hours per day and exceptions.
    fn calendars_window(&mut self, ctx: &egui::Context) {
        let Some(doc) = self.doc.as_mut() else { return };
        if !self.show_calendars {
            return;
        }
        let mut open = true;
        let mut changed = false;
        let cals = &mut doc.schedule.calendars;
        if !self.cal_sel.is_some_and(|c| cals.iter().any(|k| k.id == c)) {
            self.cal_sel = doc
                .schedule
                .project
                .default_calendar
                .filter(|c| cals.iter().any(|k| k.id == *c))
                .or(cals.first().map(|c| c.id));
        }
        let used: HashMap<v6_core::CalendarId, usize> =
            doc.schedule
                .activities
                .iter()
                .fold(HashMap::new(), |mut m, a| {
                    if let Some(c) = a.calendar.or(doc.schedule.project.default_calendar) {
                        *m.entry(c).or_default() += 1;
                    }
                    m
                });
        egui::Window::new("Calendars")
            .open(&mut open)
            .default_width(420.0)
            .show(ctx, |ui| {
                if cals.is_empty() {
                    ui.label("This project has no calendars.");
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label("Calendar");
                    let name = cals
                        .iter()
                        .find(|c| Some(c.id) == self.cal_sel)
                        .map_or(String::new(), |c| c.name.clone());
                    egui::ComboBox::from_id_salt("cal_pick")
                        .selected_text(name)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for c in cals.iter() {
                                ui.selectable_value(&mut self.cal_sel, Some(c.id), &c.name);
                            }
                        });
                });
                let Some(cal) = cals.iter_mut().find(|c| Some(c.id) == self.cal_sel) else {
                    return;
                };
                ui.label(
                    RichText::new(format!(
                        "Used by {} activities{}",
                        used.get(&cal.id).copied().unwrap_or(0),
                        if doc.schedule.project.default_calendar == Some(cal.id) {
                            " · project default"
                        } else {
                            ""
                        }
                    ))
                    .weak(),
                );
                ui.separator();
                egui::Grid::new("cal_grid")
                    .num_columns(2)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Name");
                        changed |= ui.text_edit_singleline(&mut cal.name).changed();
                        ui.end_row();
                        ui.label("Work week");
                        ui.horizontal(|ui| {
                            for (i, d) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                                .iter()
                                .enumerate()
                            {
                                if ui.checkbox(&mut cal.work_week[i], *d).changed() {
                                    // P6's own day-by-day hours no longer fit.
                                    cal.work_times = None;
                                    changed = true;
                                }
                            }
                        });
                        ui.end_row();
                        ui.label("Hours per day");
                        if ui
                            .add(
                                egui::DragValue::new(&mut cal.hours_per_day)
                                    .range(0.5..=24.0)
                                    .speed(0.25)
                                    .suffix(" h"),
                            )
                            .changed()
                        {
                            cal.work_times = None;
                            changed = true;
                        }
                        ui.end_row();
                        ui.label("Work hours");
                        match &cal.work_times {
                            Some(wt) => {
                                let hm = |t: f64| {
                                    let m = (t * 60.0).round() as i64;
                                    format!("{:02}:{:02}", m / 60 % 24, m % 60)
                                };
                                let text = (0..7)
                                    .filter(|&i| cal.work_week[i])
                                    .map(|i| {
                                        let (st, h) = wt.week[i];
                                        format!(
                                            "{} {}–{}",
                                            v6_core::Calendar::weekday_name(i),
                                            hm(st),
                                            hm(st + h)
                                        )
                                    })
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                ui.label(text).on_hover_text(
                                    "From P6. Changing the work week or hours per day replaces them with one block from 08:00.",
                                );
                            }
                            None => {
                                ui.label(
                                    RichText::new(format!(
                                        "{} h from 08:00",
                                        crate::doc::days_text(cal.hours_per_day)
                                    ))
                                    .weak(),
                                );
                            }
                        }
                        ui.end_row();
                    });
                ui.separator();
                ui.strong("Exceptions");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.cal_date)
                            .desired_width(110.0)
                            .hint_text("dd-Mon-yyyy"),
                    );
                    let date = parse_date(&self.cal_date);
                    if ui
                        .add_enabled(date.is_some(), egui::Button::new("Add holiday"))
                        .clicked()
                        && let Some(d) = date
                    {
                        cal.exceptions.insert(d, false);
                        changed = true;
                    }
                    if ui
                        .add_enabled(date.is_some(), egui::Button::new("Add work day"))
                        .clicked()
                        && let Some(d) = date
                    {
                        cal.exceptions.insert(d, true);
                        changed = true;
                    }
                });
                let mut remove = None;
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        egui::Grid::new("cal_ex").striped(true).show(ui, |ui| {
                            for (d, w) in cal.exceptions.iter_mut() {
                                ui.label(d.format("%a %d-%b-%Y").to_string());
                                let label = if *w { "Work day" } else { "Holiday" };
                                if ui.button(label).on_hover_text("Click to switch").clicked() {
                                    *w = !*w;
                                    changed = true;
                                }
                                if ui.small_button("🗑").clicked() {
                                    remove = Some(*d);
                                }
                                ui.end_row();
                            }
                        });
                        if cal.exceptions.is_empty() {
                            ui.label(RichText::new("No holidays or extra work days.").weak());
                        }
                    });
                if let Some(d) = remove {
                    cal.exceptions.remove(&d);
                    changed = true;
                }
                if !cal.work_week.iter().any(|&w| w) && !cal.exceptions.values().any(|&w| w) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "This calendar has no working days.",
                    );
                }
            });
        self.show_calendars = open;
        if changed {
            if let Some(doc) = self.doc.as_mut() {
                doc.dirty = true;
            }
            self.recalc();
        }
    }

    fn level_window(&mut self, ctx: &egui::Context) {
        let Some(doc) = self.doc.as_mut() else { return };
        let mut open = self.show_level;
        let mut action = None;
        let before = doc.schedule.level.clone();
        let resources: Vec<(u64, String)> = doc
            .schedule
            .resources
            .iter()
            .filter(|r| r.is_levelled())
            .map(|r| (r.id, format!("{}  {}", r.code, r.name)))
            .collect();
        egui::Window::new("Leveling options")
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                let o = &mut doc.schedule.level;
                ui.checkbox(
                    &mut o.within_float,
                    "Level resources only within activity total float",
                );
                ui.add_enabled_ui(o.within_float, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Preserve minimum float");
                        ui.add(
                            egui::DragValue::new(&mut o.preserve_min_float)
                                .range(0..=999)
                                .suffix(" d"),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Max percent to over-allocate");
                        ui.add(
                            egui::DragValue::new(&mut o.max_overallocation_pct)
                                .range(0.0..=500.0)
                                .suffix(" %"),
                        );
                    });
                });

                ui.separator();
                let mut all = o.resources.is_none();
                if ui.checkbox(&mut all, "Level all resources").changed() {
                    o.resources = if all {
                        None
                    } else {
                        Some(resources.iter().map(|(id, _)| *id).collect())
                    };
                }
                if let Some(list) = o.resources.as_mut() {
                    egui::ScrollArea::vertical()
                        .max_height(140.0)
                        .show(ui, |ui| {
                            for (id, label) in &resources {
                                let mut on = list.contains(id);
                                if ui.checkbox(&mut on, label).changed() {
                                    if on {
                                        list.push(*id);
                                    } else {
                                        list.retain(|x| x != id);
                                    }
                                }
                            }
                        });
                }

                ui.separator();
                ui.label("Leveling priorities (first is most important)");
                let mut remove = None;
                for (n, (key, desc)) in o.priority.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt(("level_key", n))
                            .selected_text(key.label())
                            .show_ui(ui, |ui| {
                                for k in LevelKey::ALL {
                                    ui.selectable_value(key, k, k.label());
                                }
                            });
                        ui.radio_value(desc, false, "Ascending");
                        ui.radio_value(desc, true, "Descending");
                        if ui.small_button("🗑").clicked() {
                            remove = Some(n);
                        }
                    });
                }
                if let Some(n) = remove {
                    o.priority.remove(n);
                }
                if ui.button("Add priority").clicked() {
                    o.priority.push((LevelKey::EarlyStart, false));
                }
                ui.label(
                    RichText::new(
                        "Ties go to late start, then total float, early start and ID. \
                         Level-of-effort, WBS-summary and started activities are never moved.",
                    )
                    .weak()
                    .small(),
                );
                ui.horizontal(|ui| {
                    if ui.button("Level").clicked() {
                        action = Some(true);
                    }
                    if ui.button("Remove leveling").clicked() {
                        action = Some(false);
                    }
                });
            });
        let changed = doc.schedule.level != before;
        if changed {
            doc.dirty = true;
        }
        self.show_level = open;
        if let Some(on) = action {
            self.level(on);
        } else if changed && doc.levelled {
            self.level(true);
        }
    }

    /// Help → Verano 6 Help: topics on the left, the chosen one on the right.
    fn help_window(&mut self, ctx: &egui::Context) {
        if !self.show_help {
            return;
        }
        let mut open = true;
        egui::Window::new("Verano 6 Help")
            .open(&mut open)
            .default_size([760.0, 520.0])
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(190.0);
                        for (i, t) in crate::help::TOPICS.iter().enumerate() {
                            if ui.selectable_label(self.help_topic == i, t.title).clicked() {
                                self.help_topic = i;
                            }
                        }
                    });
                    ui.separator();
                    let t =
                        &crate::help::TOPICS[self.help_topic.min(crate::help::TOPICS.len() - 1)];
                    egui::ScrollArea::vertical()
                        .id_salt(("help", self.help_topic))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(520.0);
                                ui.heading(t.title);
                                ui.add_space(6.0);
                                for para in t.body {
                                    if let Some(h) = para.strip_prefix("## ") {
                                        ui.add_space(6.0);
                                        ui.strong(h);
                                    } else if let Some(item) = para.strip_prefix("• ") {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("•");
                                            ui.label(item);
                                        });
                                    } else {
                                        ui.label(*para);
                                    }
                                    ui.add_space(3.0);
                                }
                            });
                        });
                });
            });
        self.show_help = open;
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let mut open = true;
        egui::Window::new("About Verano 6")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Verano 6").size(26.0).strong());
                    ui.label(format!("Version {}", crate::help::VERSION));
                    ui.add_space(6.0);
                    ui.label("Planning and CPM scheduling for Primavera P6 XER files.");
                    ui.label("© 2026 Danesh Selwal · MIT License");
                    ui.add_space(6.0);
                    ui.hyperlink_to("Website", crate::help::WEBSITE);
                    ui.hyperlink_to("Source code and releases", "https://github.com/DaneshSelwal/verano6");
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "Not affiliated with Oracle. Oracle, Primavera and P6 are\ntrademarks of Oracle and/or its affiliates.",
                        )
                        .small()
                        .weak(),
                    );
                });
            });
        self.show_about = open;
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.25);
            ui.label(RichText::new("Verano 6").size(40.0).strong());
            ui.label(RichText::new("Planning and scheduling").size(16.0).weak());
            ui.add_space(24.0);
            if ui
                .add(
                    egui::Button::new(RichText::new("Open…").size(16.0))
                        .min_size([220.0, 36.0].into()),
                )
                .clicked()
            {
                self.open_dialog();
            }
            ui.add_space(8.0);
            if ui
                .add(
                    egui::Button::new(RichText::new("Open demo project").size(16.0))
                        .min_size([220.0, 36.0].into()),
                )
                .clicked()
            {
                self.open_sample();
            }
            ui.add_space(8.0);
            if ui
                .add(
                    egui::Button::new(RichText::new("Getting started").size(16.0))
                        .min_size([220.0, 36.0].into()),
                )
                .clicked()
            {
                self.help_topic = 0;
                self.show_help = true;
            }
            ui.add_space(20.0);
            ui.label(
                RichText::new(
                    "Tip: drop an .xer or P6 .xml file on this window to open it. Press F1 for help.",
                )
                .weak(),
            );
            ui.label(
                RichText::new(format!("Version {}", crate::help::VERSION))
                    .small()
                    .weak(),
            );
            if let Some((m, true)) = &self.message {
                ui.add_space(16.0);
                ui.colored_label(ui.visuals().error_fg_color, m);
            }
        });
    }
}

impl eframe::App for V6App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Edits to different activities are separate undo steps.
        if self.selected != self.undo_selected {
            self.undo_selected = self.selected;
            if let Some(d) = self.doc.as_mut() {
                d.end_undo_step();
            }
        }
        let (open, save, recalc, dropped) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&OPEN),
                i.consume_shortcut(&SAVE),
                i.consume_shortcut(&RECALC),
                i.raw
                    .dropped_files
                    .first()
                    .map(|f| f.path().to_path_buf())
                    .filter(|p| !p.as_os_str().is_empty()),
            )
        });
        if ctx.input_mut(|i| i.consume_shortcut(&HELP)) {
            self.show_help = !self.show_help;
        }
        if open {
            self.open_dialog();
        }
        if save {
            self.save(false);
        }
        if recalc {
            self.recalc();
        }
        if let Some(p) = dropped {
            self.open_path(&p);
        }
        if self.doc.is_some() && !ctx.egui_wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_shortcut(&PRINT)) {
                self.export_pdf(true);
            }
            let (add, del, undo, redo) = ctx.input_mut(|i| {
                (
                    i.consume_shortcut(&ADD) || i.consume_shortcut(&ADD_MAC),
                    i.consume_shortcut(&DELETE) || i.consume_key(Modifiers::NONE, Key::Backspace),
                    i.consume_shortcut(&UNDO),
                    i.consume_shortcut(&REDO) || i.consume_shortcut(&REDO_Y),
                )
            });
            if redo {
                self.undo(true);
            } else if undo {
                self.undo(false);
            }
            if add {
                self.add_activity();
            }
            if del && self.selected.is_some() {
                self.confirm_delete = self.selected;
            }
        }

        let title = self
            .doc
            .as_ref()
            .map(Doc::title)
            .unwrap_or_else(|| "Verano 6".into());
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }

        egui::Panel::top("v6_menu").show(ui, |ui| {
            self.menu(ui);
            ui.add_space(2.0);
            self.toolbar(ui);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("v6_status").show(ui, |ui| self.status_bar(ui));
        if self.bottom == BottomTab::Hidden && self.selected.is_some() {
            self.bottom = BottomTab::Details;
        }
        if self.doc.is_some() && self.bottom != BottomTab::Hidden {
            egui::Panel::bottom("v6_details")
                .resizable(true)
                .default_size(230.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(
                            &mut self.bottom,
                            BottomTab::Details,
                            "Activity details",
                        );
                        ui.selectable_value(
                            &mut self.bottom,
                            BottomTab::Resources,
                            "Resource usage",
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button("Hide")
                                .on_hover_text("Hide panel")
                                .clicked()
                            {
                                self.bottom = BottomTab::Hidden;
                                self.selected = None;
                            }
                        });
                    });
                    ui.separator();
                    match self.bottom {
                        BottomTab::Details if self.selected.is_some() => self.details(ui),
                        BottomTab::Details => {
                            ui.label(
                                RichText::new("Select an activity to see its details.").weak(),
                            );
                        }
                        BottomTab::Resources => {
                            if let Some(doc) = &self.doc {
                                gantt::resource_panel(
                                    ui,
                                    doc,
                                    &mut self.view,
                                    &mut self.selected_resource,
                                );
                            }
                        }
                        BottomTab::Hidden => {}
                    }
                });
        }
        egui::CentralPanel::default().show(ui, |ui| {
            let Some(doc) = &self.doc else {
                self.welcome(ui);
                return;
            };
            if let Err(e) = &doc.result {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Cannot schedule: {e}. Open Tools → Check schedule for details."),
                );
            }
            self.filter_bar(ui);
            let Some(doc) = &self.doc else { return };
            let actions = gantt::show(ui, doc, &mut self.view, self.selected, &self.collapsed);
            for a in actions {
                match a {
                    Action::Select(id) => self.selected = Some(id),
                    Action::ToggleWbs(id) => {
                        if !self.collapsed.remove(&id) {
                            self.collapsed.insert(id);
                        }
                        if let Some(d) = self.doc.as_mut() {
                            d.rebuild_rows(&self.collapsed);
                        }
                    }
                }
            }
        });
        self.compare_window(&ctx);
        self.checks_window(&ctx);
        self.options_window(&ctx);
        self.calendars_window(&ctx);
        self.help_window(&ctx);
        self.about_window(&ctx);
        self.level_window(&ctx);
        self.pick_window(&ctx);
        self.confirm_window(&ctx);
        self.screenshot_step(&ctx);
    }
}

fn save_png(path: &Path, img: &egui::ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    let (w, h) = (img.width(), img.height());
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = img
        .pixels()
        .iter()
        .flat_map(|c| c.to_srgba_unmultiplied())
        .collect();
    enc.write_header()?.write_image_data(&data)?;
    Ok(())
}

/// Open a file with the system's default app (Preview, Edge, …).
fn open_with_system(path: &std::path::Path) -> std::io::Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map(|_| ())
}

/// Read a date typed as 02-Mar-2026, 2 Mar 2026 or 2026-03-02.
fn parse_date(t: &str) -> Option<chrono::NaiveDate> {
    let t = t.trim();
    ["%d-%b-%Y", "%d %b %Y", "%Y-%m-%d", "%d/%m/%Y"]
        .iter()
        .find_map(|f| chrono::NaiveDate::parse_from_str(t, f).ok())
}

/// Editable primary and secondary constraints (as in P6). Returns whether
/// anything changed.
fn constraint_rows(
    ui: &mut egui::Ui,
    sel: ActivityId,
    a: &mut v6_core::Activity,
    data_date: chrono::NaiveDate,
) -> bool {
    use v6_core::{Constraint, ConstraintKind};
    let mut changed = false;
    let mut remove = None;
    for (n, c) in a.constraints.iter_mut().enumerate().take(2) {
        ui.label(if n == 0 {
            "Constraint"
        } else {
            "Secondary constraint"
        });
        ui.horizontal(|ui| {
            let before = c.kind;
            egui::ComboBox::from_id_salt(("cstr_kind", sel, n))
                .selected_text(c.kind.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    for k in ConstraintKind::ALL {
                        ui.selectable_value(&mut c.kind, k, k.label());
                    }
                });
            if c.kind != before {
                if !c.kind.has_date() {
                    c.date = None;
                } else if c.date.is_none() {
                    c.date = Some(data_date);
                }
                changed = true;
            }
            if c.kind.has_date() {
                let shown = c
                    .date
                    .map(|d| d.format("%d-%b-%Y").to_string())
                    .unwrap_or_default();
                let id = ui.make_persistent_id(("cstr_date", sel, n));
                let mut text: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or(shown.clone());
                let r = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .desired_width(96.0)
                        .hint_text("dd-Mon-yyyy"),
                );
                let parsed = parse_date(&text);
                if r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, text.clone()));
                    if r.changed() && parsed.is_some() && parsed != c.date {
                        c.date = parsed;
                        changed = true;
                    }
                } else {
                    ui.data_mut(|d| d.remove::<String>(id));
                }
                if parsed.is_none() && !text.trim().is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, "?")
                        .on_hover_text("Type a date like 02-Mar-2026");
                }
            }
            if ui
                .small_button("🗑")
                .on_hover_text("Remove this constraint")
                .clicked()
            {
                remove = Some(n);
            }
        });
        ui.end_row();
    }
    if let Some(n) = remove {
        a.constraints.remove(n);
        changed = true;
    }
    if a.constraints.len() < 2 {
        ui.label("");
        if ui
            .small_button(if a.constraints.is_empty() {
                "➕ Add constraint"
            } else {
                "➕ Add secondary constraint"
            })
            .clicked()
        {
            a.constraints.push(Constraint {
                kind: ConstraintKind::StartOnOrAfter,
                date: Some(data_date),
            });
            changed = true;
        }
        ui.end_row();
    }
    changed
}

#[cfg(test)]
mod tests {
    #[test]
    fn typed_dates() {
        let d = chrono::NaiveDate::from_ymd_opt(2026, 3, 2);
        for t in ["02-Mar-2026", " 2 Mar 2026", "2026-03-02", "02/03/2026"] {
            assert_eq!(super::parse_date(t), d, "{t}");
        }
        assert_eq!(super::parse_date("31-Feb-2026"), None);
        assert_eq!(super::parse_date("soon"), None);
    }
}
