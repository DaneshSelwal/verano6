//! An open schedule: the model, the source XER (if any), the latest
//! calculation and the rows shown in the activity table.

use chrono::NaiveDate;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use v6_core::{ActivityId, Schedule, WbsId};
use v6_cpm::compare::Comparison;
use v6_cpm::level::{LevelReport, Overload, Usage};
use v6_cpm::{CpmError, ScheduleResult};
use v6_xer::XerFile;

#[derive(Debug, Clone)]
pub enum Row {
    Wbs {
        id: WbsId,
        depth: usize,
        label: String,
        start: Option<NaiveDate>,
        finish: Option<NaiveDate>,
        has_children: bool,
    },
    Activity {
        id: ActivityId,
        depth: usize,
    },
}

pub struct Doc {
    pub path: Option<PathBuf>,
    pub xer: Option<XerFile>,
    pub schedule: Schedule,
    pub result: Result<ScheduleResult, CpmError>,
    pub comparison: Comparison,
    pub dirty: bool,
    pub rows: Vec<Row>,
    /// Row index of each visible activity.
    pub row_of: HashMap<ActivityId, usize>,
    /// True when the schedule is resource-levelled (using `schedule.level`).
    pub levelled: bool,
    pub level_report: Option<LevelReport>,
    pub usage: Usage,
    pub overloads: Vec<Overload>,
}

/// Pseudo WBS id for activities without a (known) WBS node.
pub const NO_WBS: WbsId = u64::MAX;

impl Doc {
    pub fn new(schedule: Schedule, xer: Option<XerFile>, path: Option<PathBuf>) -> Self {
        let mut d = Self {
            path,
            xer,
            schedule,
            result: Err(CpmError::Loop(vec![])),
            comparison: Comparison::default(),
            dirty: false,
            rows: vec![],
            row_of: HashMap::new(),
            levelled: false,
            level_report: None,
            usage: HashMap::new(),
            overloads: vec![],
        };
        d.recalc(&HashSet::new());
        d
    }

    pub fn recalc(&mut self, collapsed: &HashSet<WbsId>) {
        match self.levelled {
            true => match v6_cpm::level::level(&self.schedule, &self.schedule.level) {
                Ok((r, rep)) => {
                    self.result = Ok(r);
                    self.level_report = Some(rep);
                }
                Err(e) => {
                    self.result = Err(e);
                    self.level_report = None;
                }
            },
            false => {
                self.result = v6_cpm::schedule(&self.schedule);
                self.level_report = None;
            }
        }
        self.usage = match &self.result {
            Ok(r) => v6_cpm::level::usage(&self.schedule, r),
            Err(_) => HashMap::new(),
        };
        self.overloads = v6_cpm::level::overloads(&self.schedule, &self.usage);
        self.comparison = match &self.result {
            Ok(r) => v6_cpm::compare::compare(&self.schedule, r),
            Err(_) => Comparison::default(),
        };
        self.rebuild_rows(collapsed);
    }

    pub fn title(&self) -> String {
        let name = &self.schedule.project.name;
        let file = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|f| f.to_string_lossy().into_owned());
        let star = if self.dirty { " •" } else { "" };
        match file {
            Some(f) => format!("{name} — {f}{star} — Verano 6"),
            None => format!("{name}{star} — Verano 6"),
        }
    }

    pub fn rebuild_rows(&mut self, collapsed: &HashSet<WbsId>) {
        let s = &self.schedule;
        let res = self.result.as_ref().ok();
        let known: HashSet<WbsId> = s.wbs.iter().map(|w| w.id).collect();

        let mut children: HashMap<Option<WbsId>, Vec<&v6_core::Wbs>> = HashMap::new();
        for w in &s.wbs {
            let parent = w.parent.filter(|p| known.contains(p));
            children.entry(parent).or_default().push(w);
        }
        for v in children.values_mut() {
            v.sort_by(|a, b| a.seq.cmp(&b.seq).then_with(|| a.code.cmp(&b.code)));
        }

        let mut acts: HashMap<WbsId, Vec<&v6_core::Activity>> = HashMap::new();
        for a in &s.activities {
            let w = a.wbs.filter(|w| known.contains(w)).unwrap_or(NO_WBS);
            acts.entry(w).or_default().push(a);
        }
        let start_of =
            |a: &v6_core::Activity| res.and_then(|r| r.activities.get(&a.id)).map(|x| x.start);
        for v in acts.values_mut() {
            v.sort_by(|a, b| {
                start_of(a)
                    .cmp(&start_of(b))
                    .then_with(|| a.code.cmp(&b.code))
            });
        }

        // Summary dates per WBS node, bottom-up.
        fn span(
            id: WbsId,
            children: &HashMap<Option<WbsId>, Vec<&v6_core::Wbs>>,
            acts: &HashMap<WbsId, Vec<&v6_core::Activity>>,
            res: Option<&ScheduleResult>,
            out: &mut HashMap<WbsId, (Option<NaiveDate>, Option<NaiveDate>)>,
        ) -> (Option<NaiveDate>, Option<NaiveDate>) {
            let mut lo: Option<NaiveDate> = None;
            let mut hi: Option<NaiveDate> = None;
            let mut take = |a: Option<NaiveDate>, b: Option<NaiveDate>| {
                lo = match (lo, a) {
                    (Some(x), Some(y)) => Some(x.min(y)),
                    (x, y) => x.or(y),
                };
                hi = match (hi, b) {
                    (Some(x), Some(y)) => Some(x.max(y)),
                    (x, y) => x.or(y),
                };
            };
            for a in acts.get(&id).into_iter().flatten() {
                if let Some(r) = res.and_then(|r| r.activities.get(&a.id)) {
                    take(Some(r.start), Some(r.finish));
                }
            }
            for c in children.get(&Some(id)).into_iter().flatten() {
                let (a, b) = span(c.id, children, acts, res, out);
                take(a, b);
            }
            out.insert(id, (lo, hi));
            (lo, hi)
        }
        let mut spans = HashMap::new();
        for root in children.get(&None).into_iter().flatten() {
            span(root.id, &children, &acts, res, &mut spans);
        }

        let mut rows = Vec::new();
        #[allow(clippy::too_many_arguments)]
        fn walk(
            w: &v6_core::Wbs,
            depth: usize,
            children: &HashMap<Option<WbsId>, Vec<&v6_core::Wbs>>,
            acts: &HashMap<WbsId, Vec<&v6_core::Activity>>,
            spans: &HashMap<WbsId, (Option<NaiveDate>, Option<NaiveDate>)>,
            collapsed: &HashSet<WbsId>,
            rows: &mut Vec<Row>,
        ) {
            let kids = children.get(&Some(w.id));
            let own = acts.get(&w.id);
            let (start, finish) = spans.get(&w.id).copied().unwrap_or((None, None));
            let label = if w.code.is_empty() || w.code == w.name {
                w.name.clone()
            } else {
                format!("{}  {}", w.code, w.name)
            };
            rows.push(Row::Wbs {
                id: w.id,
                depth,
                label,
                start,
                finish,
                has_children: kids.is_some_and(|k| !k.is_empty())
                    || own.is_some_and(|a| !a.is_empty()),
            });
            if collapsed.contains(&w.id) {
                return;
            }
            for a in own.into_iter().flatten() {
                rows.push(Row::Activity {
                    id: a.id,
                    depth: depth + 1,
                });
            }
            for c in kids.into_iter().flatten() {
                walk(c, depth + 1, children, acts, spans, collapsed, rows);
            }
        }
        for root in children.get(&None).into_iter().flatten() {
            walk(root, 0, &children, &acts, &spans, collapsed, &mut rows);
        }
        if let Some(orphans) = acts.get(&NO_WBS) {
            let label = if s.wbs.is_empty() {
                s.project.name.clone()
            } else {
                "(No WBS)".to_string()
            };
            let start = orphans.iter().filter_map(|a| start_of(a)).min();
            let finish = orphans
                .iter()
                .filter_map(|a| res.and_then(|r| r.activities.get(&a.id)).map(|x| x.finish))
                .max();
            rows.push(Row::Wbs {
                id: NO_WBS,
                depth: 0,
                label,
                start,
                finish,
                has_children: true,
            });
            if !collapsed.contains(&NO_WBS) {
                for a in orphans {
                    rows.push(Row::Activity { id: a.id, depth: 1 });
                }
            }
        }

        self.row_of = rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| match r {
                Row::Activity { id, .. } => Some((*id, i)),
                _ => None,
            })
            .collect();
        self.rows = rows;
    }

    /// Bytes to save: the source XER with V6's results written in, or a new XER.
    pub fn to_xer_bytes(&self) -> Vec<u8> {
        let r = self.result.as_ref().ok();
        match (&self.xer, r) {
            (Some(x), Some(r)) => {
                let mut x = x.clone();
                v6_xer::update_xer(&mut x, &self.schedule, r);
                x.to_bytes()
            }
            (Some(x), None) => x.to_bytes(),
            (None, r) => v6_xer::new_xer(&self.schedule, r).to_bytes(),
        }
    }
}
