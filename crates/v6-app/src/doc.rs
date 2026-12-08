//! An open schedule: the model, the source XER (if any), the latest
//! calculation and the rows shown in the activity table.

use chrono::NaiveDate;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use v6_core::{Activity, ActivityId, Schedule, Status, WbsId};
use v6_cpm::compare::Comparison;
use v6_cpm::level::{LevelReport, Overload, Usage};
use v6_cpm::{CpmError, ScheduleResult};
use v6_xer::XerFile;

/// How the activity table is grouped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Grouping {
    #[default]
    Wbs,
    /// By the values of one activity code type.
    Code(v6_core::CodeTypeId),
    /// One flat list.
    None,
    /// By multiple float path, most critical first.
    FloatPath,
}

/// How activities are ordered inside each group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Start,
    Finish,
    TotalFloat,
    Id,
    Name,
    Duration,
}

impl SortKey {
    pub const ALL: [Self; 6] = [
        Self::Start,
        Self::Finish,
        Self::TotalFloat,
        Self::Id,
        Self::Name,
        Self::Duration,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Finish => "Finish",
            Self::TotalFloat => "Total float",
            Self::Id => "Activity ID",
            Self::Name => "Activity name",
            Self::Duration => "Duration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Layout {
    pub group: Grouping,
    pub sort: SortKey,
    pub descending: bool,
}

/// Band ids for code-value groups (kept clear of real WBS ids).
pub const CODE_BAND: WbsId = u64::MAX / 2;
/// Band id for activities without a value of the grouping code.
pub const NO_CODE: WbsId = u64::MAX - 1;
/// Band ids for float paths (path number added).
pub const PATH_BAND: WbsId = u64::MAX / 4;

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

/// Quick activity filters, like P6's Filter bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickFilter {
    #[default]
    All,
    Critical,
    Milestones,
    NotStarted,
    InProgress,
    Completed,
    NegativeFloat,
    /// Activities that are not finished and start within 4 weeks of the
    /// data date.
    LookAhead,
}

impl QuickFilter {
    pub const ALL: [Self; 8] = [
        Self::All,
        Self::Critical,
        Self::Milestones,
        Self::NotStarted,
        Self::InProgress,
        Self::Completed,
        Self::NegativeFloat,
        Self::LookAhead,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Activities",
            Self::Critical => "Critical",
            Self::Milestones => "Milestones",
            Self::NotStarted => "Not Started",
            Self::InProgress => "In Progress",
            Self::Completed => "Completed",
            Self::NegativeFloat => "Negative Float",
            Self::LookAhead => "4-Week Look-ahead",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub kind: QuickFilter,
    /// Matches activity ID or name, ignoring case.
    pub text: String,
}

impl Filter {
    pub fn is_active(&self) -> bool {
        self.kind != QuickFilter::All || !self.text.trim().is_empty()
    }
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
    pub filter: Filter,
    pub layout: Layout,
    /// Activities shown / total after the filter.
    pub shown: usize,
    /// Position of each activity in `schedule.activities` (rebuilt with the rows).
    index: HashMap<ActivityId, usize>,
    /// Left end of the timeline (a week before the earliest date).
    pub origin: NaiveDate,
    /// Counts recalculations, so views can cache work per schedule state.
    pub generation: u64,
    /// Projects with activities in the source XER file.
    pub projects_in_file: usize,
    /// Undo/redo history of the schedule.
    history: History,
    /// Dates frozen with Project → Set baseline, for variance.
    pub baseline: Option<Baseline>,
    /// Multiple float paths of the current result, worked out when enabled
    /// in the options or when grouping by them.
    float_paths: Option<v6_cpm::paths::FloatPathMap>,
}

/// A frozen copy of each activity's start and finish, kept next to the
/// XER file as `<file>.xer.v6baseline` (a small text file).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Baseline {
    /// When it was set, as shown to the user.
    pub label: String,
    pub dates: HashMap<ActivityId, (NaiveDate, NaiveDate)>,
}

impl Baseline {
    const HEADER: &str = "V6 baseline";

    pub fn to_text(&self) -> String {
        let mut ids: Vec<_> = self.dates.keys().copied().collect();
        ids.sort_unstable();
        let mut out = format!("{}\t{}\n", Self::HEADER, self.label);
        for id in ids {
            let (s, f) = self.dates[&id];
            out += &format!("{id}\t{s}\t{f}\n");
        }
        out
    }

    /// Read a baseline file; damaged lines are skipped.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let label = lines.next()?.strip_prefix(Self::HEADER)?.trim().to_string();
        let dates = lines
            .filter_map(|l| {
                let mut f = l.split('\t');
                let id = f.next()?.trim().parse().ok()?;
                let s = f.next()?.trim().parse().ok()?;
                let e = f.next()?.trim().parse().ok()?;
                Some((id, (s, e)))
            })
            .collect();
        Some(Self { label, dates })
    }

    pub fn file_for(xer: &std::path::Path) -> PathBuf {
        let mut name = xer.as_os_str().to_owned();
        name.push(".v6baseline");
        PathBuf::from(name)
    }
}

/// Snapshots of the schedule for undo and redo. Quick edits in a row
/// (dragging a value, typing a name) are kept as one step.
#[derive(Debug, Default)]
struct History {
    undo: Vec<Schedule>,
    redo: Vec<Schedule>,
    /// The schedule as of the last recorded state.
    current: Option<Schedule>,
    last_edit: Option<std::time::Instant>,
}

/// Edits closer together than this are one undo step.
const COALESCE: std::time::Duration = std::time::Duration::from_millis(800);

/// Write a file so that it is never left half-written: write a temporary
/// file next to it, flush it to disk, then rename it over the original.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "schedule.xer".into());
    let tmp = path.with_file_name(format!(".{name}.v6-saving"));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Rows grouped by an activity code (or not grouped at all).
fn flat_rows(
    s: &Schedule,
    res: Option<&ScheduleResult>,
    group: Grouping,
    paths: Option<&v6_cpm::paths::FloatPathMap>,
    keep: impl Fn(&v6_core::Activity) -> bool,
    order: impl Fn(&&v6_core::Activity, &&v6_core::Activity) -> std::cmp::Ordering,
    collapsed: &HashSet<WbsId>,
) -> (Vec<Row>, usize) {
    let mut acts: Vec<&v6_core::Activity> = s.activities.iter().filter(|a| keep(a)).collect();
    acts.sort_by(&order);
    let mut rows = Vec::new();
    let shown = acts.len();
    let span = |list: &[&v6_core::Activity]| {
        let it = || {
            list.iter()
                .filter_map(|a| res.and_then(|r| r.activities.get(&a.id)))
        };
        (it().map(|r| r.start).min(), it().map(|r| r.finish).max())
    };
    let mut groups: Vec<(WbsId, String, Vec<&v6_core::Activity>)> = Vec::new();
    match group {
        Grouping::FloatPath => {
            let empty = HashMap::new();
            let paths = paths.unwrap_or(&empty);
            let count = paths.values().map(|p| p.0).max().unwrap_or(0);
            groups = (1..=count)
                .map(|k| (PATH_BAND + k as u64, format!("Float path {k}"), Vec::new()))
                .collect();
            let mut none = Vec::new();
            for a in acts {
                match paths.get(&a.id) {
                    Some(&(k, _)) => groups[k as usize - 1].2.push(a),
                    None => none.push(a),
                }
            }
            // Along each path, in path order.
            for g in &mut groups {
                g.2.sort_by_key(|a| paths.get(&a.id).map(|p| p.1));
            }
            groups.push((NO_CODE, "Not on a float path".into(), none));
        }
        Grouping::Code(tid) => {
            groups = s
                .code_values
                .iter()
                .filter(|v| v.code_type == tid)
                .map(|v| (CODE_BAND + v.id, v.label(), Vec::new()))
                .collect();
            let at: HashMap<WbsId, usize> =
                groups.iter().enumerate().map(|(i, g)| (g.0, i)).collect();
            let mut none = Vec::new();
            for a in acts {
                match a.codes.get(&tid).and_then(|v| at.get(&(CODE_BAND + v))) {
                    Some(&i) => groups[i].2.push(a),
                    None => none.push(a),
                }
            }
            groups.push((NO_CODE, "(No value)".into(), none));
        }
        _ => rows.extend(acts.iter().map(|a| Row::Activity { id: a.id, depth: 0 })),
    }
    for (id, label, list) in groups {
        if list.is_empty() {
            continue;
        }
        let (start, finish) = span(&list);
        rows.push(Row::Wbs {
            id,
            depth: 0,
            label,
            start,
            finish,
            has_children: true,
        });
        if !collapsed.contains(&id) {
            rows.extend(list.iter().map(|a| Row::Activity { id: a.id, depth: 1 }));
        }
    }
    (rows, shown)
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
            filter: Filter::default(),
            layout: Layout::default(),
            shown: 0,
            index: HashMap::new(),
            origin: NaiveDate::MIN,
            generation: 0,
            projects_in_file: 0,
            history: History::default(),
            float_paths: None,
            baseline: None,
        };
        d.baseline = d
            .path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(Baseline::file_for(p)).ok())
            .and_then(|t| Baseline::parse(&t));
        d.projects_in_file = d
            .xer
            .as_ref()
            .map(|x| {
                v6_xer::project_list(x)
                    .iter()
                    .filter(|(_, _, n)| *n > 0)
                    .count()
            })
            .unwrap_or(0);
        d.recalc(&HashSet::new());
        d
    }

    /// The activity with this id (constant time).
    pub fn activity(&self, id: ActivityId) -> Option<&Activity> {
        match self
            .index
            .get(&id)
            .and_then(|&i| self.schedule.activities.get(i))
        {
            Some(a) if a.id == id => Some(a),
            // Activities changed since the index was built.
            _ => self.schedule.activity(id),
        }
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
        let dd = self.schedule.project.data_date;
        let first = self
            .result
            .as_ref()
            .ok()
            .and_then(|r| {
                r.activities
                    .values()
                    .map(|a| a.early_start.min(a.start))
                    .min()
            })
            .unwrap_or(dd)
            .min(dd);
        self.origin = first
            .checked_sub_days(chrono::Days::new(7))
            .unwrap_or(first);
        self.generation += 1;
        self.float_paths = None;
        if self.schedule.options.float_paths.enabled {
            self.ensure_float_paths();
        }
        self.record();
        self.rebuild_rows(collapsed);
    }

    fn ensure_float_paths(&mut self) {
        if self.float_paths.is_none() {
            self.float_paths = Some(match &self.result {
                Ok(r) => v6_cpm::paths::float_paths(&self.schedule, r),
                Err(_) => Default::default(),
            });
        }
    }

    /// Float path and order of an activity, if paths are worked out.
    pub fn float_path(&self, id: ActivityId) -> Option<(u32, u32)> {
        self.float_paths.as_ref()?.get(&id).copied()
    }

    /// Note the schedule's state for undo, if it changed.
    fn record(&mut self) {
        let h = &mut self.history;
        let Some(cur) = &h.current else {
            h.current = Some(self.schedule.clone());
            return;
        };
        if *cur == self.schedule {
            return;
        }
        let now = std::time::Instant::now();
        let merge = h.last_edit.is_some_and(|t| now - t < COALESCE) && !h.undo.is_empty();
        let prev = h.current.replace(self.schedule.clone()).unwrap();
        if !merge {
            h.undo.push(prev);
            // Keep memory bounded on very large schedules.
            let cap = if self.schedule.activities.len() > 5_000 {
                20
            } else {
                100
            };
            if h.undo.len() > cap {
                h.undo.remove(0);
            }
        }
        h.redo.clear();
        h.last_edit = Some(now);
    }

    /// Freeze the current dates as the baseline.
    pub fn set_baseline(&mut self, label: String) -> bool {
        let Ok(r) = &self.result else { return false };
        let dates = r
            .activities
            .iter()
            .map(|(&id, a)| (id, (a.start, a.finish)))
            .collect();
        self.baseline = Some(Baseline { label, dates });
        true
    }

    /// Write (or remove) the baseline file next to the XER file.
    pub fn save_baseline(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let file = Baseline::file_for(path);
        match &self.baseline {
            Some(b) => write_atomic(&file, b.to_text().as_bytes()),
            None => match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        }
    }

    /// The duration shown in tables: remaining for work in progress,
    /// otherwise original; part-day durations as decimals ("1.5d").
    pub fn duration_text(&self, a: &Activity) -> String {
        let in_progress = a.status == Status::InProgress;
        if let Some((o, r)) = self.schedule.exact_duration_hours(a) {
            let hpd = self.schedule.calendar_for(a).hours_per_day;
            if hpd > 0.0 {
                return format!("{}d", days_text(if in_progress { r } else { o } / hpd));
            }
        }
        format!(
            "{}d",
            if in_progress {
                a.remaining_days
            } else {
                a.duration_days
            }
        )
    }

    /// Total float as shown in tables, with fractions for part-day float.
    pub fn float_text(&self, id: ActivityId) -> Option<(String, bool)> {
        let r = self.result.as_ref().ok()?.activities.get(&id)?;
        let f = r.total_float_exact?;
        Some((days_text(f), f < -1e-9))
    }

    /// Finish variance in calendar days (positive = ahead of baseline).
    pub fn finish_variance(&self, id: ActivityId) -> Option<i64> {
        let (_, bf) = *self.baseline.as_ref()?.dates.get(&id)?;
        let f = self.result.as_ref().ok()?.activities.get(&id)?.finish;
        Some((bf - f).num_days())
    }

    /// End the current undo step, so the next edit starts a new one.
    pub fn end_undo_step(&mut self) {
        self.history.last_edit = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    pub fn undo(&mut self, collapsed: &HashSet<WbsId>) -> bool {
        let Some(prev) = self.history.undo.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.schedule, prev.clone());
        self.history.redo.push(cur);
        self.history.current = Some(prev);
        self.history.last_edit = None;
        self.dirty = true;
        self.recalc(collapsed);
        true
    }

    pub fn redo(&mut self, collapsed: &HashSet<WbsId>) -> bool {
        let Some(next) = self.history.redo.pop() else {
            return false;
        };
        let cur = std::mem::replace(&mut self.schedule, next.clone());
        self.history.undo.push(cur);
        self.history.current = Some(next);
        self.history.last_edit = None;
        self.dirty = true;
        self.recalc(collapsed);
        true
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
        if self.layout.group == Grouping::FloatPath {
            self.ensure_float_paths();
        }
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
        let needle = self.filter.text.trim().to_lowercase();
        let keep = |a: &v6_core::Activity| {
            if !needle.is_empty()
                && !a.code.to_lowercase().contains(&needle)
                && !a.name.to_lowercase().contains(&needle)
            {
                return false;
            }
            let r = res.and_then(|r| r.activities.get(&a.id));
            match self.filter.kind {
                QuickFilter::All => true,
                QuickFilter::Critical => r.is_some_and(|r| r.critical),
                QuickFilter::Milestones => a.kind.is_milestone(),
                QuickFilter::NotStarted => a.status == Status::NotStarted,
                QuickFilter::InProgress => a.status == Status::InProgress,
                QuickFilter::Completed => a.status == Status::Completed,
                QuickFilter::NegativeFloat => r.and_then(|r| r.total_float).is_some_and(|f| f < 0),
                QuickFilter::LookAhead => {
                    let dd = s.project.data_date;
                    a.status != Status::Completed
                        && r.is_some_and(|r| r.start < dd + chrono::Duration::days(28))
                }
            }
        };
        let filtering = self.filter.is_active();
        for a in s.activities.iter().filter(|a| keep(a)) {
            let w = a.wbs.filter(|w| known.contains(w)).unwrap_or(NO_WBS);
            acts.entry(w).or_default().push(a);
        }
        let start_of =
            |a: &v6_core::Activity| res.and_then(|r| r.activities.get(&a.id)).map(|x| x.start);
        let layout = self.layout;
        let order = |a: &&v6_core::Activity, b: &&v6_core::Activity| {
            let ra = res.and_then(|r| r.activities.get(&a.id));
            let rb = res.and_then(|r| r.activities.get(&b.id));
            let o = match layout.sort {
                SortKey::Start => start_of(a).cmp(&start_of(b)),
                SortKey::Finish => ra.map(|r| r.finish).cmp(&rb.map(|r| r.finish)),
                SortKey::TotalFloat => ra
                    .and_then(|r| r.total_float)
                    .cmp(&rb.and_then(|r| r.total_float)),
                SortKey::Id => std::cmp::Ordering::Equal,
                SortKey::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortKey::Duration => a.duration_days.cmp(&b.duration_days),
            };
            let o = if layout.descending { o.reverse() } else { o };
            o.then_with(|| a.code.cmp(&b.code))
        };
        if layout.group != Grouping::Wbs {
            let paths = self.float_paths.as_ref();
            let (rows, shown) = flat_rows(s, res, layout.group, paths, keep, order, collapsed);
            self.shown = shown;
            self.finish_rows(rows);
            return;
        }
        for v in acts.values_mut() {
            v.sort_by(order);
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
            filtering: bool,
            rows: &mut Vec<Row>,
        ) {
            if filtering && !spans.get(&w.id).is_some_and(|(a, _)| a.is_some()) {
                return;
            }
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
                walk(
                    c,
                    depth + 1,
                    children,
                    acts,
                    spans,
                    collapsed,
                    filtering,
                    rows,
                );
            }
        }
        for root in children.get(&None).into_iter().flatten() {
            walk(
                root, 0, &children, &acts, &spans, collapsed, filtering, &mut rows,
            );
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

        self.shown = acts.values().map(Vec::len).sum();
        self.finish_rows(rows);
    }

    /// Store the rows and rebuild the lookup tables.
    fn finish_rows(&mut self, rows: Vec<Row>) {
        let s = &self.schedule;
        self.index = s
            .activities
            .iter()
            .enumerate()
            .map(|(i, a)| (a.id, i))
            .collect();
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
            (Some(x), None) => {
                let mut x = x.clone();
                v6_xer::update_xer_structure(&mut x, &self.schedule);
                x.to_bytes()
            }
            (None, r) => v6_xer::new_xer(&self.schedule, r).to_bytes(),
        }
    }

    /// A task id not used by this schedule or anywhere in its XER file.
    pub fn next_activity_id(&self) -> ActivityId {
        let own = self
            .schedule
            .activities
            .iter()
            .map(|a| a.id)
            .max()
            .unwrap_or(0)
            + 1;
        let file = self
            .xer
            .as_ref()
            .map(|x| v6_xer::next_id(x, "TASK", "task_id"))
            .unwrap_or(1);
        own.max(file)
    }

    /// The next activity ID after `like` (same prefix, number + 10), the
    /// way P6 numbers new activities.
    pub fn next_activity_code(&self, like: Option<&str>) -> String {
        let split = |c: &str| {
            let n = c.len() - c.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
            let (p, d) = c.split_at(c.len() - n);
            (p.to_string(), d.to_string())
        };
        let (prefix, digits) = like.map(split).unwrap_or(("A".into(), "1000".into()));
        // Keep the zero-padding of the activity it follows ("A0100" → "A0110").
        let width = if digits.is_empty() { 4 } else { digits.len() };
        let max = self
            .schedule
            .activities
            .iter()
            .filter_map(|a| {
                let (p, d) = split(&a.code);
                (p == prefix && !d.is_empty()).then(|| d.parse::<u64>().ok())?
            })
            .max();
        let n = max.map(|m| m + 10).unwrap_or(1000);
        format!("{prefix}{n:0width$}")
    }

    /// Add a new activity in the same WBS (and calendar) as `near`.
    pub fn add_activity(&mut self, near: Option<ActivityId>) -> ActivityId {
        self.end_undo_step();
        let near = near.and_then(|n| self.schedule.activity(n)).cloned();
        let id = self.next_activity_id();
        let code = self.next_activity_code(near.as_ref().map(|a| a.code.as_str()));
        let mut a = Activity::new(id, code, "New Activity", 5);
        if let Some(n) = &near {
            a.wbs = n.wbs;
            a.calendar = n.calendar;
        } else {
            a.wbs = self
                .schedule
                .wbs
                .iter()
                .find(|w| w.parent.is_none())
                .map(|w| w.id);
        }
        self.schedule.activities.push(a);
        self.dirty = true;
        id
    }

    /// Delete an activity with its relationships and resource assignments.
    pub fn delete_activity(&mut self, id: ActivityId) {
        self.end_undo_step();
        let s = &mut self.schedule;
        s.activities.retain(|a| a.id != id);
        s.relationships
            .retain(|r| r.predecessor != id && r.successor != id);
        s.assignments.retain(|a| a.activity != id);
        self.dirty = true;
    }
}

/// Days with up to two decimals, without trailing zeros: 3, 1.5, 0.25.
pub fn days_text(d: f64) -> String {
    let t = format!("{:.2}", d);
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0".into() } else { t.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_by_float_path() {
        let none = HashSet::new();
        let mut d = Doc::new(crate::sample::sample_schedule(), None, None);
        assert_eq!(d.float_path(d.schedule.activities[0].id), None);
        d.layout.group = Grouping::FloatPath;
        d.rebuild_rows(&none);
        let Some(Row::Wbs { id, label, .. }) = d.rows.first() else {
            panic!("no band")
        };
        assert_eq!((*id, label.as_str()), (PATH_BAND + 1, "Float path 1"));
        // Path 1 is listed in path order and is critical.
        let mut order = 0;
        for r in &d.rows[1..] {
            let Row::Activity { id, .. } = r else { break };
            let (p, k) = d.float_path(*id).unwrap();
            assert_eq!(p, 1);
            assert!(k > order);
            order = k;
            assert!(d.result.as_ref().unwrap().activities[id].critical);
        }
        assert!(order > 1);
        // Every activity is shown once.
        let shown = d
            .rows
            .iter()
            .filter(|r| matches!(r, Row::Activity { .. }))
            .count();
        assert_eq!(shown, d.schedule.activities.len());
    }

    #[test]
    fn group_by_code_and_sort() {
        let none = HashSet::new();
        let mut d = Doc::new(crate::sample::sample_schedule(), None, None);
        let n = d.schedule.activities.len();
        let acts = |d: &Doc| {
            d.rows
                .iter()
                .filter_map(|r| match r {
                    Row::Activity { id, .. } => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        d.layout.group = Grouping::Code(1);
        d.rebuild_rows(&none);
        let bands = d
            .rows
            .iter()
            .filter(|r| matches!(r, Row::Wbs { .. }))
            .count();
        assert_eq!(bands, 4, "CL, GC, MEP, DES");
        assert_eq!(acts(&d).len(), n);
        // Activities in each band all carry that band's value.
        let mut band = 0;
        for r in &d.rows {
            match r {
                Row::Wbs { id, .. } => band = *id - CODE_BAND,
                Row::Activity { id, .. } => {
                    assert_eq!(d.activity(*id).unwrap().codes.get(&1), Some(&band))
                }
            }
        }
        // Floor: activities without a floor go in "(No value)".
        d.layout.group = Grouping::Code(2);
        d.rebuild_rows(&none);
        assert!(
            d.rows
                .iter()
                .any(|r| matches!(r, Row::Wbs { id, .. } if *id == NO_CODE))
        );
        // Collapsing a band hides its activities.
        let collapsed: HashSet<WbsId> = [NO_CODE].into();
        d.rebuild_rows(&collapsed);
        assert!(acts(&d).len() < n);
        // Flat list sorted by name, descending.
        d.layout = Layout {
            group: Grouping::None,
            sort: SortKey::Name,
            descending: true,
        };
        d.rebuild_rows(&none);
        let names: Vec<String> = acts(&d)
            .iter()
            .map(|id| d.activity(*id).unwrap().name.to_lowercase())
            .collect();
        assert_eq!(names.len(), n);
        assert!(names.windows(2).all(|w| w[0] >= w[1]));
        // Filters still apply.
        d.filter.kind = QuickFilter::Milestones;
        d.rebuild_rows(&none);
        assert_eq!(d.shown, 2);
    }

    #[test]
    fn baseline_round_trip_and_variance() {
        let mut d = Doc::new(crate::sample::sample_schedule(), None, None);
        assert!(d.set_baseline("now".into()));
        let id = d
            .schedule
            .activities
            .iter()
            .find(|a| a.status == Status::NotStarted && a.duration_days > 0)
            .unwrap()
            .id;
        assert_eq!(d.finish_variance(id), Some(0));
        let b = d.baseline.clone().unwrap();
        let text = b.to_text() + "junk line\n1\tbad\n";
        assert_eq!(Baseline::parse(&text), Some(b));
        assert_eq!(Baseline::parse("nonsense"), None);
        // Longer work moves the finish later: negative variance.
        let i = d
            .schedule
            .activities
            .iter()
            .position(|a| a.id == id)
            .unwrap();
        d.schedule.activities[i].duration_days += 5;
        d.recalc(&HashSet::new());
        assert!(d.finish_variance(id).unwrap() < 0);
    }

    #[test]
    fn undo_and_redo_edits() {
        let none = HashSet::new();
        let mut d = Doc::new(crate::sample::sample_schedule(), None, None);
        assert!(!d.can_undo());
        let before = d.schedule.clone();
        d.schedule.activities[0].duration_days += 3;
        d.recalc(&none);
        // A quick second edit joins the same step.
        d.schedule.activities[0].duration_days += 1;
        d.recalc(&none);
        d.end_undo_step();
        let id = d.add_activity(None);
        d.recalc(&none);
        assert!(d.schedule.activity(id).is_some());
        assert!(d.undo(&none));
        assert!(d.schedule.activity(id).is_none());
        assert!(d.undo(&none));
        assert_eq!(d.schedule, before);
        assert!(!d.can_undo());
        assert!(d.redo(&none) && d.redo(&none));
        assert!(d.schedule.activity(id).is_some());
        assert!(!d.can_redo());
        // F9 without changes adds no step.
        d.recalc(&none);
        assert!(d.undo(&none) && d.undo(&none) && !d.can_undo());
    }

    #[test]
    fn add_number_filter_and_delete_activities() {
        let mut d = Doc::new(crate::sample::sample_schedule(), None, None);
        let n = d.schedule.activities.len();
        let first = d.schedule.activities[0].clone();
        let id = d.add_activity(Some(first.id));
        let a = d.schedule.activity(id).unwrap().clone();
        assert_eq!(a.wbs, first.wbs);
        assert!(!d.schedule.activities[..n].iter().any(|x| x.code == a.code));
        assert!(d.schedule.activities[..n].iter().all(|x| x.id < id));
        d.schedule.relationships.push(v6_core::Relationship {
            predecessor: first.id,
            successor: id,
            kind: v6_core::RelType::FinishToStart,
            lag_days: 0,
        });
        d.recalc(&HashSet::new());

        d.filter.text = a.code.clone();
        d.rebuild_rows(&HashSet::new());
        assert_eq!(d.shown, 1);
        assert!(d.row_of.contains_key(&id));
        d.filter.text = "no such activity".into();
        d.rebuild_rows(&HashSet::new());
        assert_eq!(d.shown, 0);
        assert!(d.rows.is_empty());
        d.filter = Filter::default();

        d.delete_activity(id);
        d.recalc(&HashSet::new());
        assert_eq!(d.schedule.activities.len(), n);
        assert!(
            !d.schedule
                .relationships
                .iter()
                .any(|r| r.successor == id || r.predecessor == id)
        );
        let max = d
            .schedule
            .activities
            .iter()
            .filter_map(|a| a.code.strip_prefix('D')?.parse::<u64>().ok())
            .max()
            .unwrap();
        assert_eq!(
            d.next_activity_code(Some("D1010")),
            format!("D{}", max + 10)
        );
        assert_eq!(d.next_activity_code(Some("X")), "X1000");
        // Numbering keeps the padding of the activity it follows.
        d.schedule
            .activities
            .push(Activity::new(9001, "Q1", "Q", 1));
        d.schedule
            .activities
            .push(Activity::new(9002, "R0005", "R", 1));
        assert_eq!(d.next_activity_code(Some("Q1")), "Q11");
        assert_eq!(d.next_activity_code(Some("R0005")), "R0015");
    }

    #[test]
    fn saving_replaces_the_file_in_one_step() {
        let dir = std::env::temp_dir().join(format!("v6-save-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("plan.xer");
        std::fs::write(&path, b"old").unwrap();
        write_atomic(&path, b"new contents").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new contents");
        // No temporary file is left behind.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn days_text_trims_zeros() {
        assert_eq!(super::days_text(3.0), "3");
        assert_eq!(super::days_text(1.5), "1.5");
        assert_eq!(super::days_text(0.25), "0.25");
        assert_eq!(super::days_text(-0.001), "0");
        assert_eq!(super::days_text(-2.5), "-2.5");
    }
}
