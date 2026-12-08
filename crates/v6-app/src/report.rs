//! The printable Gantt report: the activity table and bar chart as shown
//! (same grouping, sort, filter and collapsed bands), split over pages.

use crate::doc::{Doc, Row};
use crate::pdf::{Pdf, Rgb, fit, text_width};
use chrono::{Datelike, NaiveDate};
use v6_core::{ActivityKind, Status};

/// Paper sizes in points (landscape).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Paper {
    A4,
    #[default]
    A3,
    Letter,
    Tabloid,
}

impl Paper {
    pub const ALL: [Self; 4] = [Self::A4, Self::A3, Self::Letter, Self::Tabloid];
    pub fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4 landscape",
            Self::A3 => "A3 landscape",
            Self::Letter => "Letter landscape",
            Self::Tabloid => "Tabloid / Ledger (11×17)",
        }
    }
    fn size(self) -> (f32, f32) {
        match self {
            Self::A4 => (842.0, 595.0),
            Self::A3 => (1191.0, 842.0),
            Self::Letter => (792.0, 612.0),
            Self::Tabloid => (1224.0, 792.0),
        }
    }
}

const INK: Rgb = Rgb(27, 37, 64);
const MUTED: Rgb = Rgb(110, 120, 145);
const GRID: Rgb = Rgb(220, 226, 238);
const BAND: Rgb = Rgb(232, 238, 250);
const CRIT: Rgb = Rgb(214, 69, 69);
const NORMAL: Rgb = Rgb(46, 160, 90);
const ACTUAL: Rgb = Rgb(70, 120, 220);
const BASELINE: Rgb = Rgb(214, 160, 30);
const SUMMARY: Rgb = Rgb(30, 30, 40);
const DATA_DATE: Rgb = Rgb(60, 110, 230);

const MARGIN: f32 = 28.0;
const ROW: f32 = 13.0;
const FONT: f32 = 7.5;
const HEAD: f32 = 52.0; // title block
const SCALE: f32 = 26.0; // timescale
const FOOT: f32 = 26.0;
/// (title, width, right-aligned)
const COLS: [(&str, f32, bool); 6] = [
    ("Activity ID", 62.0, false),
    ("Activity name", 196.0, false),
    ("Dur", 30.0, true),
    ("Start", 56.0, false),
    ("Finish", 56.0, false),
    ("Float", 32.0, true),
];

fn d(date: NaiveDate) -> String {
    date.format("%d-%b-%y").to_string()
}

/// Build the report for the rows currently shown.
pub fn gantt_pdf(doc: &Doc, paper: Paper, printed: NaiveDate) -> Pdf {
    let (w, h) = paper.size();
    let s = &doc.schedule;
    let mut pdf = Pdf::new(w, h, &format!("{} - Gantt chart", s.project.name));
    let res = doc.result.as_ref().ok();

    let table_w: f32 = COLS.iter().map(|c| c.1).sum();
    let chart_x = MARGIN + table_w;
    let chart_w = w - MARGIN - chart_x;
    let body_top = MARGIN + HEAD + SCALE;
    let per_page = (((h - MARGIN - FOOT) - body_top) / ROW).floor().max(1.0) as usize;
    let rows = &doc.rows;
    let pages = rows.len().div_ceil(per_page).max(1);

    // Timeline: whole project, from the earliest date to the latest finish.
    let mut lo = s.project.data_date;
    let mut hi = s.project.data_date;
    if let Some(r) = res {
        for a in r.activities.values() {
            lo = lo.min(a.start);
            hi = hi.max(a.finish);
        }
    }
    if let Some(b) = &doc.baseline {
        for (bs, bf) in b.dates.values() {
            lo = lo.min(*bs);
            hi = hi.max(*bf);
        }
    }
    let lo = lo - chrono::Duration::days(lo.weekday().num_days_from_monday() as i64 + 3);
    let hi = hi + chrono::Duration::days(10);
    let span = (hi - lo).num_days().max(1) as f32;
    let ppd = chart_w / span;
    let x_of = |date: NaiveDate| chart_x + (date - lo).num_days() as f32 * ppd;

    let finish = res.map(|r| d(r.project_finish_date)).unwrap_or("-".into());
    for page_no in 0..pages {
        let p = pdf.add_page();
        // Title block.
        p.text(MARGIN, MARGIN + 14.0, 14.0, true, INK, &s.project.name);
        let sub = format!(
            "{}   Data date {}   Finish {}   {} activities   Printed {}",
            s.project.code,
            d(s.project.data_date),
            finish,
            doc.shown,
            d(printed)
        );
        p.text(MARGIN, MARGIN + 30.0, 8.0, false, MUTED, &sub);
        p.text_right(w - MARGIN, MARGIN + 14.0, 10.0, true, INK, "Verano 6");
        p.text_right(w - MARGIN, MARGIN + 30.0, 8.0, false, MUTED, "Gantt chart");
        let top = MARGIN + HEAD;
        p.line(MARGIN, top - 8.0, w - MARGIN, top - 8.0, 0.8, INK);

        // Column headings and timescale.
        p.fill_rect(MARGIN, top, w - 2.0 * MARGIN, SCALE, BAND);
        let mut x = MARGIN;
        for (title, cw, right) in COLS {
            if right {
                p.text_right(x + cw - 4.0, top + SCALE - 9.0, FONT, true, INK, title);
            } else {
                p.text(x + 4.0, top + SCALE - 9.0, FONT, true, INK, title);
            }
            x += cw;
        }
        // Months on the top line, then weeks or months below.
        let mut m = NaiveDate::from_ymd_opt(lo.year(), lo.month(), 1).unwrap_or(lo);
        while m < hi {
            let next = if m.month() == 12 {
                NaiveDate::from_ymd_opt(m.year() + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(m.year(), m.month() + 1, 1)
            }
            .unwrap_or(hi);
            let x0 = x_of(m.max(lo));
            let x1 = x_of(next.min(hi));
            p.line(x0, top, x0, top + SCALE, 0.4, MUTED);
            let label = if x1 - x0 > 46.0 {
                m.format("%b %Y").to_string()
            } else if x1 - x0 > 16.0 {
                m.format("%b").to_string()
            } else {
                String::new()
            };
            p.text(x0 + 3.0, top + 10.0, FONT, true, INK, &label);
            m = next;
        }
        if ppd * 7.0 >= 14.0 {
            let mut wk = lo;
            while wk < hi {
                let x0 = x_of(wk);
                p.line(x0, top + 13.0, x0, top + SCALE, 0.3, MUTED);
                if ppd * 7.0 >= 22.0 {
                    p.text(
                        x0 + 2.0,
                        top + SCALE - 4.0,
                        6.0,
                        false,
                        MUTED,
                        &wk.format("%d").to_string(),
                    );
                }
                wk += chrono::Duration::days(7);
            }
        }

        // Rows.
        let first = page_no * per_page;
        let slice = &rows[first.min(rows.len())..(first + per_page).min(rows.len())];
        let body_bottom = body_top + slice.len() as f32 * ROW;
        // Data date line.
        let xd = x_of(s.project.data_date);
        p.line(xd, top, xd, body_bottom.max(body_top), 0.8, DATA_DATE);
        for (i, row) in slice.iter().enumerate() {
            let y = body_top + i as f32 * ROW;
            let base = y + ROW - 3.5;
            let mid = y + ROW / 2.0;
            match row {
                Row::Wbs {
                    depth,
                    label,
                    start,
                    finish,
                    ..
                } => {
                    let shade = Rgb(
                        232 - (*depth as u8).min(4) * 8,
                        238 - (*depth as u8).min(4) * 6,
                        250,
                    );
                    p.fill_rect(MARGIN, y, w - 2.0 * MARGIN, ROW, shade);
                    let indent = 4.0 + *depth as f32 * 8.0;
                    let room = COLS[0].1 + COLS[1].1 + COLS[2].1 - indent - 4.0;
                    p.text(
                        MARGIN + indent,
                        base,
                        FONT,
                        true,
                        INK,
                        &fit(label, FONT, true, room),
                    );
                    let sx = MARGIN + COLS[0].1 + COLS[1].1 + COLS[2].1;
                    if let Some(a) = start {
                        p.text(sx + 4.0, base, FONT, true, INK, &d(*a));
                    }
                    if let Some(b) = finish {
                        p.text(sx + COLS[3].1 + 4.0, base, FONT, true, INK, &d(*b));
                    }
                    if let (Some(a), Some(b)) = (start, finish) {
                        let x0 = x_of(*a);
                        let x1 = x_of(*b + chrono::Duration::days(1));
                        p.fill_rect(x0, mid - 2.0, (x1 - x0).max(1.0), 3.0, SUMMARY);
                        for xe in [x0, x1] {
                            p.fill_poly(
                                &[
                                    (xe - 2.5, mid + 1.0),
                                    (xe + 2.5, mid + 1.0),
                                    (xe, mid + 4.0),
                                ],
                                SUMMARY,
                            );
                        }
                    }
                }
                Row::Activity { id, depth } => {
                    let Some(a) = doc.activity(*id) else { continue };
                    let r = res.and_then(|r| r.activities.get(id));
                    let mut x = MARGIN;
                    let indent = 4.0 + *depth as f32 * 8.0;
                    let dur = if a.status == Status::InProgress {
                        a.remaining_days
                    } else {
                        a.duration_days
                    };
                    let started = a.status != Status::NotStarted;
                    let done = a.status == Status::Completed;
                    let cells = [
                        a.code.clone(),
                        a.name.clone(),
                        format!("{dur}d"),
                        r.map(|r| d(r.start) + if started { " A" } else { "" })
                            .unwrap_or_default(),
                        r.map(|r| d(r.finish) + if done { " A" } else { "" })
                            .unwrap_or_default(),
                        r.and_then(|r| r.total_float)
                            .map(|f| f.to_string())
                            .unwrap_or_default(),
                    ];
                    for (k, text) in cells.iter().enumerate() {
                        let (_, cw, right) = COLS[k];
                        let pad = if k == 0 { indent } else { 4.0 };
                        let t = fit(text, FONT, false, cw - pad - 4.0);
                        let color =
                            if k == 5 && r.and_then(|r| r.total_float).is_some_and(|f| f < 0) {
                                CRIT
                            } else {
                                INK
                            };
                        if right {
                            p.text_right(x + cw - 4.0, base, FONT, false, color, &t);
                        } else {
                            p.text(x + pad, base, FONT, false, color, &t);
                        }
                        x += cw;
                    }
                    if let Some(&(bs, bf)) = doc.baseline.as_ref().and_then(|b| b.dates.get(id)) {
                        let x0 = x_of(bs);
                        let x1 = x_of(bf + chrono::Duration::days(1)).max(x0 + 1.0);
                        p.fill_rect(x0, mid + 3.0, x1 - x0, 1.6, BASELINE);
                    }
                    let Some(r) = r else { continue };
                    let color = if r.critical { CRIT } else { NORMAL };
                    let x0 = x_of(r.early_start);
                    let x1 = x_of(r.early_finish);
                    if a.kind.is_milestone() || r.early_start == r.early_finish {
                        let xm = if a.kind == ActivityKind::FinishMilestone {
                            x1
                        } else {
                            x0
                        };
                        let fill = if done { ACTUAL } else { color };
                        p.fill_poly(
                            &[
                                (xm, mid - 4.0),
                                (xm + 4.0, mid),
                                (xm, mid + 4.0),
                                (xm - 4.0, mid),
                            ],
                            fill,
                        );
                    } else {
                        let bw = (x1 - x0).max(1.0);
                        match a.status {
                            Status::Completed => p.fill_rect(x0, mid - 3.0, bw, 6.0, ACTUAL),
                            Status::InProgress => {
                                p.fill_rect(x0, mid - 3.0, bw, 6.0, color);
                                let xd = xd.clamp(x0, x0 + bw);
                                p.fill_rect(x0, mid - 3.0, xd - x0, 6.0, ACTUAL);
                            }
                            Status::NotStarted => p.fill_rect(x0, mid - 3.0, bw, 6.0, color),
                        }
                    }
                    // Name beside the bar, when there is room on the page.
                    let label_x = x1.max(x0) + 5.0;
                    let room = w - MARGIN - label_x;
                    if room > 30.0 {
                        p.text(
                            label_x,
                            base,
                            6.0,
                            false,
                            MUTED,
                            &fit(&a.name, 6.0, false, room),
                        );
                    }
                }
            }
            p.line(MARGIN, y + ROW, chart_x, y + ROW, 0.3, GRID);
        }
        // Frame and column rules.
        let frame_h = body_bottom.max(body_top) - top;
        p.stroke_rect(MARGIN, top, w - 2.0 * MARGIN, frame_h, 0.6, MUTED);
        // Column rules: through the headings and activity rows, but not
        // through band names, which may run across columns.
        let mut x = MARGIN;
        for (k, (_, cw, _)) in COLS.iter().enumerate() {
            x += cw;
            let full = k + 1 == COLS.len();
            p.line(x, top, x, top + SCALE, 0.4, MUTED);
            for (i, row) in slice.iter().enumerate() {
                if full || matches!(row, Row::Activity { .. }) {
                    let y = body_top + i as f32 * ROW;
                    p.line(x, y, x, y + ROW, 0.4, MUTED);
                }
            }
        }

        // Legend and page number.
        let fy = h - MARGIN - 6.0;
        let mut lx = MARGIN;
        for (label, c, kind) in [
            ("Critical", CRIT, 0),
            ("Non-critical", NORMAL, 0),
            ("Actual", ACTUAL, 0),
            ("Milestone", INK, 1),
            ("Baseline", BASELINE, 2),
            ("Data date", DATA_DATE, 3),
        ] {
            if kind == 2 && doc.baseline.is_none() {
                continue;
            }
            match kind {
                1 => p.fill_poly(
                    &[
                        (lx + 5.0, fy - 7.0),
                        (lx + 9.0, fy - 3.0),
                        (lx + 5.0, fy + 1.0),
                        (lx + 1.0, fy - 3.0),
                    ],
                    c,
                ),
                2 => p.fill_rect(lx, fy - 4.0, 12.0, 2.0, c),
                3 => p.line(lx + 6.0, fy - 8.0, lx + 6.0, fy + 2.0, 1.0, c),
                _ => p.fill_rect(lx, fy - 6.0, 12.0, 6.0, c),
            }
            p.text(lx + 16.0, fy, 7.0, false, INK, label);
            lx += 16.0 + text_width(label, 7.0, false) + 16.0;
        }
        p.text_right(
            w - MARGIN,
            fy,
            7.0,
            false,
            MUTED,
            &format!("Page {} of {}", page_no + 1, pages),
        );
    }
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn report_pages_follow_the_rows() {
        let doc = Doc::new(crate::sample::sample_schedule(), None, None);
        let today = NaiveDate::from_ymd_opt(2026, 1, 20).unwrap();
        let pdf = gantt_pdf(&doc, Paper::A3, today);
        assert_eq!(pdf.page_count(), 1);
        let small = gantt_pdf(&doc, Paper::A4, today);
        let bytes = small.to_bytes();
        assert!(bytes.starts_with(b"%PDF"));
        assert!(String::from_utf8_lossy(&bytes).contains("Office Fit"));

        // A big schedule spreads over many pages; every page is numbered.
        let mut s = crate::sample::sample_schedule();
        let base = s.activities.clone();
        for k in 1..40u64 {
            for a in &base {
                let mut b = a.clone();
                b.id += k * 1000;
                b.code = format!("{}-{k}", a.code);
                s.activities.push(b);
            }
        }
        let mut big = Doc::new(s, None, None);
        big.rebuild_rows(&HashSet::new());
        let pdf = gantt_pdf(&big, Paper::A3, today);
        assert!(pdf.page_count() > 10);
        let text = String::from_utf8_lossy(&pdf.to_bytes()).into_owned();
        let n = pdf.page_count();
        assert!(text.contains(&format!("Page {n} of {n}")));
    }
}
