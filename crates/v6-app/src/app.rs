use crate::doc::{Doc, NO_WBS};
use crate::gantt::{self, Action, GanttView};
use crate::sample::sample_schedule;
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers, RichText};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use v6_core::{ActivityId, ResourceId, Status, WbsId};
use v6_cpm::level::LevelOptions;
use v6_cpm::{CpmError, Warning};

const OPEN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
const SAVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
const RECALC: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F9);

pub struct V6App {
    doc: Option<Doc>,
    view: GanttView,
    selected: Option<ActivityId>,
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
    level_within_float: bool,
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
}

impl V6App {
    pub fn new(_cc: &eframe::CreationContext<'_>, launch: Launch) -> Self {
        let mut app = Self {
            doc: None,
            view: GanttView::default(),
            selected: None,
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
            level_within_float: false,
        };
        if let Some(p) = launch.open {
            app.open_path(&p);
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
        if launch.level {
            app.level(true);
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
            .add_filter("P6 XER", &["xer", "XER"])
            .pick_file()
        {
            self.open_path(&p);
        }
    }

    fn open_path(&mut self, p: &Path) {
        let loaded = std::fs::read(p)
            .map_err(|e| e.to_string())
            .and_then(|b| v6_xer::XerFile::parse(&b).map_err(|e| e.to_string()))
            .and_then(|x| {
                v6_xer::load_schedule(&x)
                    .map(|s| (s, x))
                    .map_err(|e| e.to_string())
            });
        match loaded {
            Ok((s, x)) => self.set_doc(Doc::new(s, Some(x), Some(p.to_path_buf()))),
            Err(e) => self.error(format!("Could not open {}: {e}", p.display())),
        }
    }

    fn save(&mut self, choose: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        let path = match (&doc.path, choose) {
            (Some(p), false) => Some(p.clone()),
            _ => {
                let name = format!(
                    "{}.xer",
                    doc.schedule.project.code.replace(['/', '\\'], "-")
                );
                rfd::FileDialog::new()
                    .add_filter("P6 XER", &["xer"])
                    .set_file_name(name)
                    .save_file()
            }
        };
        let Some(path) = path else { return };
        match std::fs::write(&path, doc.to_xer_bytes()) {
            Ok(()) => {
                doc.path = Some(path.clone());
                doc.dirty = false;
                self.info(format!("Saved {}", path.display()));
            }
            Err(e) => self.error(format!("Could not save {}: {e}", path.display())),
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
                Err(e) => format!("Cannot schedule: {e}. See Schedule → Checks."),
            };
            self.info(msg);
        }
    }

    fn level(&mut self, on: bool) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.leveling = on.then_some(LevelOptions {
            within_float: self.level_within_float,
        });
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
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui
                    .add(
                        egui::Button::new("Open XER…")
                            .shortcut_text(ui.ctx().format_shortcut(&OPEN)),
                    )
                    .clicked()
                {
                    ui.close();
                    self.open_dialog();
                }
                if ui.button("Open demo project").clicked() {
                    ui.close();
                    self.open_sample();
                }
                ui.separator();
                let has = self.doc.is_some();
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
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Schedule", |ui| {
                let has = self.doc.is_some();
                if ui
                    .add_enabled(has, egui::Button::new("Schedule now").shortcut_text("F9"))
                    .clicked()
                {
                    ui.close();
                    self.recalc();
                }
                if ui
                    .add_enabled(has, egui::Button::new("Compare with P6 dates…"))
                    .clicked()
                {
                    ui.close();
                    self.show_compare = true;
                }
                if ui
                    .add_enabled(has, egui::Button::new("Schedule checks…"))
                    .clicked()
                {
                    ui.close();
                    self.show_checks = true;
                }
                ui.separator();
                if ui
                    .add_enabled(has, egui::Button::new("Level resources"))
                    .clicked()
                {
                    ui.close();
                    self.level(true);
                }
                let levelled = self.doc.as_ref().is_some_and(|d| d.leveling.is_some());
                if ui
                    .add_enabled(levelled, egui::Button::new("Remove leveling"))
                    .clicked()
                {
                    ui.close();
                    self.level(false);
                }
                ui.checkbox(&mut self.level_within_float, "Level within float only");
                if ui
                    .add_enabled(has, egui::Button::new("Resource usage"))
                    .clicked()
                {
                    ui.close();
                    self.bottom = BottomTab::Resources;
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
                ui.separator();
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
                egui::widgets::global_theme_preference_buttons(ui);
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.button("📂 Open").clicked() {
                self.open_dialog();
            }
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("💾 Save"))
                .clicked()
            {
                self.save(false);
            }
            ui.separator();
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("▶ Schedule (F9)"))
                .clicked()
            {
                self.recalc();
            }
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("⚖ Compare with P6"))
                .clicked()
            {
                self.show_compare = true;
            }
            if ui
                .add_enabled(self.doc.is_some(), egui::Button::new("✔ Checks"))
                .clicked()
            {
                self.show_checks = true;
            }
            ui.separator();
            let has = self.doc.is_some();
            let levelled = self.doc.as_ref().is_some_and(|d| d.leveling.is_some());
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
            if doc.leveling.is_some() {
                ui.separator();
                ui.label(RichText::new("Levelled").strong());
            }
            if !doc.schedule.resources.is_empty() {
                ui.separator();
                let days: HashSet<_> = doc.overloads.iter().map(|o| (o.resource, o.date)).collect();
                if days.is_empty() {
                    ui.label("No resource overloads");
                } else {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("{} resource-days over limit", days.len()),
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
                        ui.set_width(380.0);
                        let a = &mut doc.schedule.activities[idx];
                        ui.heading(&a.code);
                        egui::Grid::new("act_fields")
                            .num_columns(2)
                            .spacing([12.0, 4.0])
                            .show(ui, |ui| {
                                ui.label("Name");
                                changed |= ui
                                    .add(
                                        egui::TextEdit::singleline(&mut a.name)
                                            .desired_width(260.0),
                                    )
                                    .changed();
                                ui.end_row();
                                ui.label("Type");
                                ui.label(a.kind.label());
                                ui.end_row();
                                ui.label("Status");
                                ui.label(a.status.label());
                                ui.end_row();
                                ui.label("Original duration");
                                let enabled =
                                    !a.kind.is_milestone() && a.status == Status::NotStarted;
                                let r = ui.add_enabled(
                                    enabled,
                                    egui::DragValue::new(&mut a.duration_days)
                                        .range(0..=100_000)
                                        .suffix(" d"),
                                );
                                if r.changed() {
                                    a.remaining_days = a.duration_days;
                                    changed = true;
                                }
                                ui.end_row();
                                if a.status == Status::InProgress {
                                    ui.label("Remaining duration");
                                    changed |= ui
                                        .add(
                                            egui::DragValue::new(&mut a.remaining_days)
                                                .range(0..=100_000)
                                                .suffix(" d"),
                                        )
                                        .changed();
                                    ui.end_row();
                                }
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
                                for c in &a.constraints {
                                    ui.label("Constraint");
                                    ui.label(format!(
                                        "{}{}",
                                        c.kind.label(),
                                        c.date
                                            .map(|d| format!(" {}", d.format("%d-%b-%Y")))
                                            .unwrap_or_default()
                                    ));
                                    ui.end_row();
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
                                        r.total_float
                                            .map(|v| format!("{v} d"))
                                            .unwrap_or("—".into()),
                                    );
                                    ui.end_row();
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
                        let gaps = doc.result.as_ref().ok().map(|r| &r.relationship_gaps);
                        for (title, is_pred) in [("Predecessors", true), ("Successors", false)] {
                            ui.strong(title);
                            egui::Grid::new(title)
                                .striped(true)
                                .num_columns(5)
                                .spacing([10.0, 2.0])
                                .show(ui, |ui| {
                                    for (ri, rel) in doc.schedule.relationships.iter().enumerate() {
                                        let other = if is_pred && rel.successor == sel {
                                            rel.predecessor
                                        } else if !is_pred && rel.predecessor == sel {
                                            rel.successor
                                        } else {
                                            continue;
                                        };
                                        let Some(o) = doc.schedule.activity(other) else {
                                            continue;
                                        };
                                        if ui.link(&o.code).clicked() {
                                            jump = Some(other);
                                        }
                                        ui.label(&o.name);
                                        ui.label(rel.kind.code());
                                        ui.label(if rel.lag_days == 0 {
                                            String::new()
                                        } else {
                                            format!("{:+}d", rel.lag_days)
                                        });
                                        match gaps.and_then(|g| g.get(ri).copied().flatten()) {
                                            Some(0) => ui.label(RichText::new("driving").strong()),
                                            Some(g) => {
                                                ui.label(RichText::new(format!("gap {g}d")).weak())
                                            }
                                            None => ui.label(""),
                                        };
                                        ui.end_row();
                                    }
                                });
                            ui.add_space(6.0);
                        }
                    });
                });
            });

        if changed {
            doc.dirty = true;
            doc.recalc(&self.collapsed);
        }
        if let Some(j) = jump {
            self.selected = Some(j);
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
                        let a = doc.schedule.activity(m.activity);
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
        let mut open = self.show_checks;
        let mut jump = None;
        egui::Window::new("Schedule checks").open(&mut open).default_size([560.0, 400.0]).show(ctx, |ui| {
            let code = |id: ActivityId| doc.schedule.activity(id).map(|a| a.code.clone()).unwrap_or_else(|| id.to_string());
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

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(ui.available_height() * 0.25);
            ui.label(RichText::new("Verano 6").size(40.0).strong());
            ui.label(RichText::new("Planning and scheduling").size(16.0).weak());
            ui.add_space(24.0);
            if ui
                .add(
                    egui::Button::new(RichText::new("Open XER…").size(16.0))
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
                    format!("Cannot schedule: {e}. Open Schedule → Checks for details."),
                );
            }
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
