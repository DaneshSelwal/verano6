//! The main view: an activity table on the left and a Gantt chart on the
//! right, painted row by row so large schedules stay fast.

use crate::doc::{Doc, Row};
use chrono::{Datelike, Days, NaiveDate};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Shape, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};
use std::collections::HashSet;
use v6_core::{ActivityId, ActivityKind, Status, WbsId};

pub const ROW_H: f32 = 22.0;
const HEADER_H: f32 = 44.0;
const COLUMNS: [(&str, f32); 7] = [
    ("Activity ID", 92.0),
    ("Activity name", 260.0),
    ("Dur", 44.0),
    ("Start", 84.0),
    ("Finish", 84.0),
    ("Float", 48.0),
    ("BL Var", 52.0),
];

pub fn table_width() -> f32 {
    COLUMNS.iter().map(|c| c.1).sum()
}

pub struct GanttView {
    /// Pixels per calendar day.
    pub px_per_day: f32,
    /// Days between the timeline origin and the left edge of the chart.
    pub scroll_days: f32,
    pub show_links: bool,
    pub show_float: bool,
    /// Draw baseline bars under the current bars.
    pub show_baseline: bool,
    /// Bring this activity into view on the next frame.
    pub scroll_to: Option<ActivityId>,
}

impl Default for GanttView {
    fn default() -> Self {
        Self {
            px_per_day: 9.0,
            scroll_days: 0.0,
            show_links: true,
            show_float: true,
            show_baseline: true,
            scroll_to: None,
        }
    }
}

pub enum Action {
    Select(ActivityId),
    ToggleWbs(WbsId),
}

struct Palette {
    text: Color32,
    weak: Color32,
    grid: Color32,
    stripe: Color32,
    wbs_bg: [Color32; 3],
    selected: Color32,
    critical: Color32,
    normal: Color32,
    actual: Color32,
    summary: Color32,
    float: Color32,
    baseline: Color32,
    link: Color32,
    link_critical: Color32,
    data_date: Color32,
    nonwork: Color32,
}

impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                text: Color32::from_gray(225),
                weak: Color32::from_gray(150),
                grid: Color32::from_gray(55),
                stripe: Color32::from_gray(32),
                wbs_bg: [
                    Color32::from_rgb(46, 52, 66),
                    Color32::from_rgb(40, 46, 58),
                    Color32::from_rgb(36, 40, 50),
                ],
                selected: Color32::from_rgb(40, 70, 120),
                critical: Color32::from_rgb(232, 84, 84),
                normal: Color32::from_rgb(76, 175, 110),
                actual: Color32::from_rgb(90, 140, 230),
                summary: Color32::from_gray(200),
                float: Color32::from_gray(120),
                baseline: Color32::from_rgb(214, 160, 30),
                link: Color32::from_gray(120),
                link_critical: Color32::from_rgb(200, 90, 90),
                data_date: Color32::from_rgb(90, 150, 255),
                nonwork: Color32::from_rgba_unmultiplied(255, 255, 255, 8),
            }
        } else {
            Self {
                text: Color32::from_gray(25),
                weak: Color32::from_gray(110),
                grid: Color32::from_gray(215),
                stripe: Color32::from_gray(247),
                wbs_bg: [
                    Color32::from_rgb(214, 224, 240),
                    Color32::from_rgb(226, 234, 245),
                    Color32::from_rgb(236, 241, 249),
                ],
                selected: Color32::from_rgb(190, 215, 250),
                critical: Color32::from_rgb(214, 48, 49),
                normal: Color32::from_rgb(40, 150, 80),
                actual: Color32::from_rgb(50, 100, 210),
                summary: Color32::from_gray(40),
                float: Color32::from_gray(140),
                baseline: Color32::from_rgb(235, 185, 60),
                link: Color32::from_gray(140),
                link_critical: Color32::from_rgb(200, 60, 60),
                data_date: Color32::from_rgb(40, 110, 240),
                nonwork: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
            }
        }
    }
}

fn fmt_date(d: NaiveDate) -> String {
    d.format("%d-%b-%y").to_string()
}

fn add_days(d: NaiveDate, n: i64) -> NaiveDate {
    if n >= 0 {
        d.checked_add_days(Days::new(n as u64))
    } else {
        d.checked_sub_days(Days::new((-n) as u64))
    }
    .unwrap_or(d)
}

/// Draw `text` clipped to `rect`, vertically centred.
fn cell(p: &egui::Painter, rect: Rect, text: &str, align: Align2, font: &FontId, color: Color32) {
    let p = p.with_clip_rect(rect.intersect(p.clip_rect()));
    let x = match align.x() {
        egui::Align::Min => rect.left() + 6.0,
        egui::Align::Center => rect.center().x,
        egui::Align::Max => rect.right() - 6.0,
    };
    p.text(pos2(x, rect.center().y), align, text, font.clone(), color);
}

pub fn timeline_origin(doc: &Doc) -> NaiveDate {
    doc.origin
}

pub fn show(
    ui: &mut Ui,
    doc: &Doc,
    view: &mut GanttView,
    selected: Option<ActivityId>,
    collapsed: &HashSet<WbsId>,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let pal = Palette::new(ui.visuals().dark_mode);
    let font = FontId::proportional(13.0);
    let small = FontId::proportional(11.0);
    let origin = timeline_origin(doc);
    let res = doc.result.as_ref().ok();
    let main_cal = doc
        .schedule
        .project
        .default_calendar
        .and_then(|c| doc.schedule.calendars.iter().find(|x| x.id == c))
        .or(doc.schedule.calendars.first());

    let full = ui.available_rect_before_wrap();
    let tw = table_width();
    let gantt_x0 = full.left() + tw + 1.0;
    // Pan/zoom input below takes effect on the next frame.
    let ppd = view.px_per_day;
    let scroll_days = view.scroll_days;
    let x_of = |d: NaiveDate| gantt_x0 + ((d - origin).num_days() as f32 - scroll_days) * ppd;

    // ---------- Header ----------
    let (header, header_resp) = ui.allocate_exact_size(vec2(full.width(), HEADER_H), Sense::drag());
    let p = ui.painter();
    p.rect_filled(header, 0.0, pal.wbs_bg[0]);
    let mut x = header.left();
    for (name, w) in COLUMNS {
        let r = Rect::from_min_size(pos2(x, header.top()), vec2(w, HEADER_H));
        let align = if matches!(name, "Dur" | "Float") {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        };
        cell(p, r, name, align, &font, pal.text);
        p.line_segment(
            [pos2(r.right(), r.top()), pos2(r.right(), r.bottom())],
            Stroke::new(1.0, pal.grid),
        );
        x += w;
    }
    let scale = Rect::from_min_max(pos2(gantt_x0, header.top()), header.right_bottom());
    let sp = p.with_clip_rect(scale);
    let mid = header.top() + HEADER_H / 2.0;
    sp.line_segment(
        [pos2(scale.left(), mid), pos2(scale.right(), mid)],
        Stroke::new(1.0, pal.grid),
    );
    let first_day = scroll_days.floor() as i64;
    let visible_days = (scale.width() / ppd).ceil() as i64 + 2;
    let mut last_top_label = f32::NEG_INFINITY;
    for k in 0..visible_days {
        let d = add_days(origin, first_day + k);
        let x = x_of(d);
        // Top tier: months (or years when zoomed far out).
        let top_break = if ppd < 1.2 {
            d.ordinal() == 1
        } else {
            d.day() == 1
        };
        if top_break || k == 0 {
            if top_break {
                sp.line_segment(
                    [pos2(x, header.top()), pos2(x, mid)],
                    Stroke::new(1.0, pal.grid),
                );
            }
            let label = if ppd < 1.2 {
                d.format("%Y").to_string()
            } else {
                d.format("%b %Y").to_string()
            };
            let lx = x.max(scale.left()) + 4.0;
            if lx > last_top_label + 60.0 {
                sp.text(
                    pos2(lx, header.top() + HEADER_H / 4.0),
                    Align2::LEFT_CENTER,
                    label,
                    small.clone(),
                    pal.text,
                );
                last_top_label = lx;
            }
        }
        // Bottom tier: days, weeks or months depending on zoom.
        let (tick, label) = if ppd >= 16.0 {
            (true, d.day().to_string())
        } else if ppd >= 3.0 {
            (
                d.weekday() == chrono::Weekday::Mon,
                d.format("%d").to_string(),
            )
        } else {
            (
                d.day() == 1,
                d.format("%b")
                    .to_string()
                    .chars()
                    .next()
                    .unwrap_or(' ')
                    .to_string(),
            )
        };
        if tick {
            sp.line_segment(
                [pos2(x, mid), pos2(x, header.bottom())],
                Stroke::new(1.0, pal.grid),
            );
            sp.text(
                pos2(x + 3.0, mid + HEADER_H / 4.0),
                Align2::LEFT_CENTER,
                label,
                small.clone(),
                pal.weak,
            );
        }
    }
    if header_resp.dragged()
        && header_resp
            .interact_pointer_pos()
            .is_some_and(|p| p.x > gantt_x0)
    {
        view.scroll_days -= header_resp.drag_delta().x / ppd;
    }

    // ---------- Body ----------
    let body_top = header.bottom();
    let body_hover = ui.rect_contains_pointer(Rect::from_min_max(
        pos2(full.left(), body_top),
        full.right_bottom(),
    ));
    if body_hover {
        let (dx, zoom, pointer) = ui.input(|i| {
            (
                i.smooth_scroll_delta.x,
                i.zoom_delta(),
                i.pointer.hover_pos(),
            )
        });
        if dx != 0.0 {
            view.scroll_days -= dx / ppd;
        }
        if zoom != 1.0 {
            // Zoom around the pointer so the date under it stays put.
            let px = pointer.map(|p| p.x).unwrap_or(gantt_x0).max(gantt_x0);
            let day_at = view.scroll_days + (px - gantt_x0) / ppd;
            view.px_per_day = (ppd * zoom).clamp(0.3, 80.0);
            view.scroll_days = day_at - (px - gantt_x0) / view.px_per_day;
        }
    }

    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let mut area = egui::ScrollArea::vertical()
        .id_salt("v6_rows")
        .auto_shrink([false, false]);
    if let Some(id) = view.scroll_to.take()
        && let Some(&row) = doc.row_of.get(&id)
    {
        area = area.vertical_scroll_offset((row as f32 * ROW_H - 4.0 * ROW_H).max(0.0));
    }
    area.show_rows(ui, ROW_H, doc.rows.len(), |ui, range| {
        let clip = ui.clip_rect();
        let painter = ui.painter().clone();
        let gclip = Rect::from_min_max(
            pos2(gantt_x0, clip.top()),
            pos2(full.right(), clip.bottom()),
        );
        let gp = painter.with_clip_rect(gclip);

        // Non-working days and the data date, behind everything.
        if let Some(cal) = main_cal.filter(|_| ppd >= 5.0) {
            for k in 0..visible_days {
                let d = add_days(origin, first_day + k);
                if !cal.is_work_day(d) {
                    let x = x_of(d);
                    gp.rect_filled(
                        Rect::from_min_max(pos2(x, clip.top()), pos2(x + ppd, clip.bottom())),
                        0.0,
                        pal.nonwork,
                    );
                }
            }
        }

        let mut origin_y = None;
        for i in range.clone() {
            let (rect, resp) = ui.allocate_exact_size(vec2(full.width(), ROW_H), Sense::click());
            origin_y.get_or_insert(rect.top() - i as f32 * ROW_H);
            let row = &doc.rows[i];
            let table = Rect::from_min_size(rect.min, vec2(tw, ROW_H));
            let grect = Rect::from_min_max(pos2(gantt_x0, rect.top()), rect.max);

            let is_sel = matches!(row, Row::Activity { id, .. } if Some(*id) == selected);
            let bg = match row {
                _ if is_sel => Some(pal.selected),
                Row::Wbs { depth, .. } => Some(pal.wbs_bg[(*depth).min(2)]),
                Row::Activity { .. } if i % 2 == 1 => Some(pal.stripe),
                _ => None,
            };
            if let Some(bg) = bg {
                painter.rect_filled(table, 0.0, bg);
                if !matches!(row, Row::Activity { .. }) || is_sel {
                    gp.rect_filled(grect, 0.0, bg.gamma_multiply(0.5));
                }
            }

            let mut x = rect.left();
            let mut col = |k: usize| {
                let r = Rect::from_min_size(pos2(x, rect.top()), vec2(COLUMNS[k].1, ROW_H));
                x += COLUMNS[k].1;
                r
            };
            let c = [col(0), col(1), col(2), col(3), col(4), col(5), col(6)];

            match row {
                Row::Wbs {
                    id,
                    depth,
                    label,
                    start,
                    finish,
                    has_children,
                } => {
                    let indent = 6.0 + *depth as f32 * 14.0;
                    let tri = Rect::from_min_size(
                        pos2(rect.left() + indent - 4.0, rect.top()),
                        vec2(16.0, ROW_H),
                    );
                    if *has_children {
                        let open = !collapsed.contains(id);
                        painter.text(
                            tri.center(),
                            Align2::CENTER_CENTER,
                            if open { "▾" } else { "▸" },
                            font.clone(),
                            pal.text,
                        );
                    }
                    let name_rect =
                        Rect::from_min_max(pos2(tri.right(), rect.top()), c[2].left_bottom());
                    let bold = FontId::proportional(13.0);
                    cell(
                        &painter,
                        name_rect,
                        label,
                        Align2::LEFT_CENTER,
                        &bold,
                        pal.text,
                    );
                    if let Some(s) = start {
                        cell(
                            &painter,
                            c[3],
                            &fmt_date(*s),
                            Align2::LEFT_CENTER,
                            &font,
                            pal.text,
                        );
                    }
                    if let Some(f) = finish {
                        cell(
                            &painter,
                            c[4],
                            &fmt_date(*f),
                            Align2::LEFT_CENTER,
                            &font,
                            pal.text,
                        );
                    }
                    if let (Some(s), Some(f)) = (start, finish) {
                        let x0 = x_of(*s);
                        let x1 = x_of(add_days(*f, 1));
                        let y = rect.center().y;
                        let bar = Rect::from_min_max(pos2(x0, y - 3.0), pos2(x1, y + 3.0));
                        gp.rect_filled(bar, 1.0, pal.summary);
                        for xx in [x0, x1] {
                            gp.add(Shape::convex_polygon(
                                vec![
                                    pos2(xx - 4.0, y - 3.0),
                                    pos2(xx + 4.0, y - 3.0),
                                    pos2(xx, y + 6.0),
                                ],
                                pal.summary,
                                Stroke::NONE,
                            ));
                        }
                    }
                    let clicked_tri = resp.clicked()
                        && resp.interact_pointer_pos().is_some_and(|p| tri.contains(p));
                    if *has_children && (clicked_tri || resp.double_clicked()) {
                        actions.push(Action::ToggleWbs(*id));
                    }
                }
                Row::Activity { id, depth } => {
                    let Some(a) = doc.activity(*id) else {
                        continue;
                    };
                    let r = res.and_then(|r| r.activities.get(id));
                    let indent = *depth as f32 * 14.0;
                    cell(
                        &painter,
                        c[0].with_min_x(c[0].left() + indent.min(40.0)),
                        &a.code,
                        Align2::LEFT_CENTER,
                        &font,
                        pal.text,
                    );
                    cell(
                        &painter,
                        c[1],
                        &a.name,
                        Align2::LEFT_CENTER,
                        &font,
                        pal.text,
                    );
                    cell(
                        &painter,
                        c[2],
                        &doc.duration_text(a),
                        Align2::RIGHT_CENTER,
                        &font,
                        pal.text,
                    );
                    if let Some(r) = r {
                        let started = a.status != Status::NotStarted;
                        let s_txt = fmt_date(r.start) + if started { " A" } else { "" };
                        let f_txt = fmt_date(r.finish)
                            + if a.status == Status::Completed {
                                " A"
                            } else {
                                ""
                            };
                        cell(&painter, c[3], &s_txt, Align2::LEFT_CENTER, &font, pal.text);
                        cell(&painter, c[4], &f_txt, Align2::LEFT_CENTER, &font, pal.text);
                        if let Some((tf, negative)) = doc.float_text(a.id) {
                            let color = if negative { pal.critical } else { pal.text };
                            cell(&painter, c[5], &tf, Align2::RIGHT_CENTER, &font, color);
                        }

                        if let Some(v) = doc.finish_variance(a.id) {
                            let color = if v < 0 { pal.critical } else { pal.text };
                            cell(
                                &painter,
                                c[6],
                                &format!("{v}d"),
                                Align2::RIGHT_CENTER,
                                &font,
                                color,
                            );
                        }

                        // Bar.
                        let y = rect.center().y;
                        if view.show_baseline
                            && let Some(&(bs, bf)) =
                                doc.baseline.as_ref().and_then(|b| b.dates.get(&a.id))
                        {
                            // Inclusive finish: the bar covers the finish day.
                            let bx0 = x_of(bs);
                            let bx1 = x_of(add_days(bf, 1)).max(bx0 + 2.0);
                            gp.rect_filled(
                                Rect::from_min_max(pos2(bx0, y + 6.5), pos2(bx1, y + 9.5)),
                                1.0,
                                pal.baseline,
                            );
                        }
                        let color = if r.critical { pal.critical } else { pal.normal };
                        let x0 = x_of(r.early_start);
                        let x1 = x_of(r.early_finish);
                        if a.kind.is_milestone() || (r.early_start == r.early_finish) {
                            let xm = if a.kind == ActivityKind::FinishMilestone {
                                x1
                            } else {
                                x0
                            };
                            let fill = if a.status == Status::Completed {
                                pal.actual
                            } else {
                                color
                            };
                            gp.add(Shape::convex_polygon(
                                vec![
                                    pos2(xm, y - 7.0),
                                    pos2(xm + 7.0, y),
                                    pos2(xm, y + 7.0),
                                    pos2(xm - 7.0, y),
                                ],
                                fill,
                                Stroke::new(1.0, pal.text.gamma_multiply(0.5)),
                            ));
                        } else {
                            let bar = Rect::from_min_max(
                                pos2(x0, y - 6.0),
                                pos2(x1.max(x0 + 2.0), y + 6.0),
                            );
                            match a.status {
                                Status::Completed => {
                                    gp.rect_filled(bar, 2.0, pal.actual);
                                }
                                Status::InProgress => {
                                    let xd = x_of(doc.schedule.project.data_date)
                                        .clamp(bar.left(), bar.right());
                                    gp.rect_filled(bar, 2.0, color);
                                    gp.rect_filled(
                                        bar.with_max_x(xd),
                                        CornerRadius::same(2),
                                        pal.actual,
                                    );
                                }
                                Status::NotStarted => {
                                    gp.rect_filled(bar, 2.0, color);
                                }
                            }
                            if is_sel {
                                gp.rect_stroke(
                                    bar.expand(1.5),
                                    3.0,
                                    Stroke::new(1.5, pal.text),
                                    StrokeKind::Outside,
                                );
                            }
                        }
                        if view.show_float
                            && r.late_finish > r.early_finish
                            && a.status != Status::Completed
                        {
                            let xf = x_of(r.late_finish);
                            gp.line_segment(
                                [pos2(x1, y + 8.0), pos2(xf, y + 8.0)],
                                Stroke::new(1.5, pal.float),
                            );
                            gp.line_segment(
                                [pos2(xf, y + 5.0), pos2(xf, y + 11.0)],
                                Stroke::new(1.5, pal.float),
                            );
                        }
                        if ppd >= 4.0 {
                            gp.text(
                                pos2(x1 + 10.0, y),
                                Align2::LEFT_CENTER,
                                &a.name,
                                small.clone(),
                                pal.weak,
                            );
                        }
                    }
                    if resp.clicked() {
                        actions.push(Action::Select(*id));
                    }
                }
            }
            painter.line_segment(
                [
                    pos2(rect.left(), rect.bottom()),
                    pos2(rect.left() + tw, rect.bottom()),
                ],
                Stroke::new(0.5, pal.grid),
            );
        }

        // Relationship lines between visible rows.
        if let (Some(oy), Some(r), true) = (origin_y, res, view.show_links) {
            let y_of = |row: usize| oy + row as f32 * ROW_H + ROW_H / 2.0;
            for (ri, rel) in doc.schedule.relationships.iter().enumerate() {
                let (Some(&rp), Some(&rq)) = (
                    doc.row_of.get(&rel.predecessor),
                    doc.row_of.get(&rel.successor),
                ) else {
                    continue;
                };
                if rp.max(rq) < range.start || rp.min(rq) >= range.end {
                    continue;
                }
                let (Some(a), Some(b)) = (
                    r.activities.get(&rel.predecessor),
                    r.activities.get(&rel.successor),
                ) else {
                    continue;
                };
                use v6_core::RelType::*;
                let (xa, from_start) = match rel.kind {
                    FinishToStart | FinishToFinish => (x_of(a.early_finish), false),
                    StartToStart | StartToFinish => (x_of(a.early_start), true),
                };
                let (xb, to_start) = match rel.kind {
                    FinishToStart | StartToStart => (x_of(b.early_start), true),
                    FinishToFinish | StartToFinish => (x_of(b.early_finish), false),
                };
                let driving = r.relationship_gaps[ri] == Some(0);
                let color = if driving && a.critical && b.critical {
                    pal.link_critical
                } else {
                    pal.link
                };
                let stroke = Stroke::new(1.0, color);
                let (ya, yb) = (y_of(rp), y_of(rq));
                let elbow = if from_start { xa - 6.0 } else { xa + 6.0 };
                let pts = if to_start && elbow <= xb - 3.0 {
                    vec![pos2(xa, ya), pos2(elbow, ya), pos2(elbow, yb), pos2(xb, yb)]
                } else {
                    let approach = if to_start { xb - 8.0 } else { xb + 8.0 };
                    let ymid = ya + (yb - ya).signum() * ROW_H / 2.0;
                    vec![
                        pos2(xa, ya),
                        pos2(elbow, ya),
                        pos2(elbow, ymid),
                        pos2(approach, ymid),
                        pos2(approach, yb),
                        pos2(xb, yb),
                    ]
                };
                gp.add(Shape::line(pts, stroke));
                let dir = if to_start { 1.0 } else { -1.0 };
                gp.add(Shape::convex_polygon(
                    vec![
                        pos2(xb, yb),
                        pos2(xb - 5.0 * dir, yb - 3.5),
                        pos2(xb - 5.0 * dir, yb + 3.5),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
        }

        let xd = x_of(doc.schedule.project.data_date);
        let mut y = clip.top();
        while y < clip.bottom() {
            gp.line_segment(
                [pos2(xd, y), pos2(xd, (y + 6.0).min(clip.bottom()))],
                Stroke::new(1.5, pal.data_date),
            );
            y += 10.0;
        }
        painter.line_segment(
            [
                pos2(gantt_x0 - 1.0, clip.top()),
                pos2(gantt_x0 - 1.0, clip.bottom()),
            ],
            Stroke::new(1.0, pal.grid),
        );
    });
    actions
}

/// Resource usage panel: a resource list on the left (same width as the
/// activity table) and a daily histogram aligned with the Gantt timeline.
pub fn resource_panel(
    ui: &mut Ui,
    doc: &Doc,
    view: &mut GanttView,
    selected: &mut Option<v6_core::ResourceId>,
) {
    let pal = Palette::new(ui.visuals().dark_mode);
    let small = FontId::proportional(11.0);
    let full = ui.available_rect_before_wrap();
    let tw = table_width();
    let gantt_x0 = full.left() + tw + 1.0;
    let origin = timeline_origin(doc);
    let ppd = view.px_per_day;
    let scroll_days = view.scroll_days;
    let x_of = |d: NaiveDate| gantt_x0 + ((d - origin).num_days() as f32 - scroll_days) * ppd;

    if doc.schedule.resources.is_empty() {
        ui.label(RichText::new("This schedule has no resources.").weak());
        return;
    }
    if selected.is_none_or(|id| doc.schedule.resource(id).is_none()) {
        *selected = doc.schedule.resources.first().map(|r| r.id);
    }

    // Left: resource list.
    let list_rect = Rect::from_min_max(full.min, pos2(full.left() + tw - 8.0, full.bottom()));
    ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
        egui::ScrollArea::vertical()
            .id_salt("rsrc_list")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("rsrc_grid")
                    .num_columns(4)
                    .spacing([10.0, 2.0])
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("Resource");
                        ui.strong("Type");
                        ui.strong("Limit");
                        ui.strong("Peak");
                        ui.end_row();
                        for r in &doc.schedule.resources {
                            let peak = doc
                                .usage
                                .get(&r.id)
                                .and_then(|m| m.values().copied().reduce(f64::max))
                                .unwrap_or(0.0);
                            let over = doc.overloads.iter().any(|o| o.resource == r.id);
                            let label = format!("{}  {}", r.code, r.name);
                            let text = if over {
                                RichText::new(label).color(pal.critical)
                            } else {
                                RichText::new(label)
                            };
                            let cal = r
                                .calendar
                                .and_then(|c| doc.schedule.calendars.iter().find(|k| k.id == c))
                                .map_or("the activities' own calendars".to_string(), |c| {
                                    format!("{} (for resource-dependent activities)", c.name)
                                });
                            if ui
                                .selectable_label(*selected == Some(r.id), text)
                                .on_hover_text(format!("Calendar: {cal}"))
                                .clicked()
                            {
                                *selected = Some(r.id);
                            }
                            ui.label(r.kind.label());
                            ui.label(
                                r.max_units_per_day
                                    .map(fmt_units)
                                    .unwrap_or_else(|| "—".into()),
                            );
                            let peak_txt = RichText::new(fmt_units(peak));
                            ui.label(if over {
                                peak_txt.color(pal.critical)
                            } else {
                                peak_txt
                            });
                            ui.end_row();
                        }
                    });
            });
    });

    // Right: histogram for the selected resource.
    let chart = Rect::from_min_max(pos2(gantt_x0, full.top() + 4.0), full.right_bottom());
    let resp = ui.interact(chart, ui.scope_id().with("histogram"), Sense::drag());
    if resp.dragged() {
        view.scroll_days -= resp.drag_delta().x / ppd;
    }
    let p = ui.painter().with_clip_rect(chart);
    p.line_segment(
        [
            pos2(gantt_x0 - 1.0, chart.top()),
            pos2(gantt_x0 - 1.0, chart.bottom()),
        ],
        Stroke::new(1.0, pal.grid),
    );
    let Some(res) = selected.and_then(|id| doc.schedule.resource(id)) else {
        return;
    };
    let days = doc.usage.get(&res.id);
    let peak = days
        .and_then(|m| m.values().copied().reduce(f64::max))
        .unwrap_or(0.0);
    let top = peak.max(res.max_units_per_day.unwrap_or(0.0)).max(1.0) * 1.15;
    let plot = chart.shrink2(vec2(0.0, 14.0));
    let y_of = |u: f64| plot.bottom() - (u / top) as f32 * plot.height();

    let first_day = scroll_days.floor() as i64;
    let visible_days = (chart.width() / ppd).ceil() as i64 + 2;
    for k in 0..visible_days {
        let d = add_days(origin, first_day + k);
        let Some(&u) = days.and_then(|m| m.get(&d)) else {
            continue;
        };
        let x = x_of(d);
        let over = res.is_levelled() && res.max_units_per_day.is_some_and(|m| u > m + 1e-9);
        let color = if over { pal.critical } else { pal.actual };
        let bar = Rect::from_min_max(
            pos2(x + 0.5, y_of(u)),
            pos2(x + (ppd - 1.0).max(1.0), plot.bottom()),
        );
        p.rect_filled(bar, 0.0, color);
    }
    p.line_segment(
        [
            pos2(chart.left(), plot.bottom()),
            pos2(chart.right(), plot.bottom()),
        ],
        Stroke::new(1.0, pal.grid),
    );
    if let Some(m) = res.max_units_per_day {
        let y = y_of(m);
        let mut x = chart.left();
        while x < chart.right() {
            p.line_segment(
                [pos2(x, y), pos2((x + 6.0).min(chart.right()), y)],
                Stroke::new(1.5, pal.text),
            );
            x += 10.0;
        }
        p.text(
            pos2(chart.left() + 6.0, y - 2.0),
            Align2::LEFT_BOTTOM,
            format!("Limit {}", fmt_units(m)),
            small.clone(),
            pal.text,
        );
    }
    p.text(
        pos2(chart.left() + 6.0, chart.top() + 2.0),
        Align2::LEFT_TOP,
        format!("{} — {} — units per day", res.code, res.name),
        small,
        pal.weak,
    );
    let xd = x_of(doc.schedule.project.data_date);
    p.line_segment(
        [pos2(xd, chart.top()), pos2(xd, chart.bottom())],
        Stroke::new(1.0, pal.data_date),
    );
}

pub fn fmt_units(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}
