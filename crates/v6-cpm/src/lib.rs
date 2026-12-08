//! Critical path method (CPM) scheduler for Verano 6.
//!
//! Standard textbook CPM: a forward pass for early dates, a backward pass for
//! late dates, total float (start, finish or smallest float), free float =
//! the slack before the earliest successor is affected. Supports FS/SS/FF/SF
//! relationships with positive or negative lags counted on a chosen calendar,
//! per-activity calendars, primary and secondary constraints (including as
//! late as possible), level-of-effort and WBS-summary activities, expected
//! finish dates, suspend/resume, and progress (actual dates, remaining
//! duration) against a data date with retained logic or progress override.
//! Critical activities are found by a total float limit or the longest path. Instants follow the convention in `v6_core`: start-of-day, with
//! exclusive finishes.

pub mod check;
pub mod compare;
pub mod level;
pub mod paths;
mod slots;

use chrono::NaiveDate;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use v6_core::calendar::{next, prev};
use v6_core::{
    Activity, ActivityId, ActivityKind, Calendar, ConstraintKind, CriticalBy, FloatKind,
    LagCalendar, ProgressLogic, RelType, Schedule, Status,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityResult {
    /// Instants (start-of-day). `early_finish`/`late_finish` are exclusive.
    pub early_start: NaiveDate,
    pub early_finish: NaiveDate,
    pub late_start: NaiveDate,
    pub late_finish: NaiveDate,
    /// Inclusive dates for display, the way planners read them.
    pub start: NaiveDate,
    pub finish: NaiveDate,
    pub late_start_date: NaiveDate,
    pub late_finish_date: NaiveDate,
    /// Working days. `None` for completed activities.
    pub total_float: Option<i64>,
    pub free_float: Option<i64>,
    /// Total float in working days including parts of a day (equal to
    /// `total_float` for whole-day schedules).
    pub total_float_exact: Option<f64>,
    pub critical: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Warning {
    OpenStart(ActivityId),
    OpenFinish(ActivityId),
    NegativeFloat(ActivityId, i64),
    MissingActivity {
        predecessor: ActivityId,
        successor: ActivityId,
    },
    Unsupported(ActivityId, &'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum CpmError {
    /// Relationships form a loop; lists the activities caught in it.
    Loop(Vec<ActivityId>),
}

impl std::fmt::Display for CpmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CpmError::Loop(ids) => write!(f, "relationship loop through {} activities", ids.len()),
        }
    }
}

impl std::error::Error for CpmError {}

#[derive(Debug, Clone)]
pub struct ScheduleResult {
    pub activities: HashMap<ActivityId, ActivityResult>,
    /// Gap (working days of the successor's calendar) for each relationship in
    /// `Schedule::relationships`, `None` if an endpoint is missing.
    /// A gap of 0 means the relationship is driving.
    pub relationship_gaps: Vec<Option<i64>>,
    /// Exclusive project finish instant.
    pub project_finish: NaiveDate,
    /// Inclusive project finish date.
    pub project_finish_date: NaiveDate,
    pub warnings: Vec<Warning>,
}

impl ScheduleResult {
    pub fn critical_count(&self) -> usize {
        self.activities.values().filter(|r| r.critical).count()
    }
}

/// Latest working-day start at or before `t`. In slot mode the end of a
/// working day also counts, as P6 places a start milestone there.
fn snap_start_back(cal: &Calendar, t: NaiveDate) -> NaiveDate {
    if cal.slots.is_some() {
        return if cal.is_work_day(t) {
            t
        } else {
            cal.snap_finish(t)
        };
    }
    let mut d = t;
    for _ in 0..366 * 50 {
        if cal.is_work_day(d) {
            return d;
        }
        d = prev(d);
    }
    t
}

/// Earliest exclusive finish at or after `t`.
fn snap_finish_forward(cal: &Calendar, t: NaiveDate) -> NaiveDate {
    if let Some(sl) = cal.slots {
        if cal.is_work_day(prev(t)) {
            return t;
        }
        let (day, k) = sl.split(t);
        // The start of a day, before work begins, is the end of the
        // previous working day.
        if k <= sl.from && cal.is_work_day(sl.join(prev(day), sl.from)) {
            return t;
        }
        // Otherwise the end of the next working day, as in day mode.
        let (next_day, _) = sl.split(cal.snap_start(t));
        return sl.join(next_day, sl.to);
    }
    let mut d = t;
    for _ in 0..366 * 50 {
        if cal.is_work_day(prev(d)) {
            return d;
        }
        d = next(d);
    }
    t
}

/// Longest duration in a calendar's units (days, or slots in slot mode).
fn max_units(cal: &Calendar) -> i64 {
    v6_core::MAX_WORK_DAYS * cal.slots.map_or(1, |s| s.per_day)
}

/// Where a finish milestone sits at or after `t`. In slot mode it may sit
/// at the start of work (P6 puts an unlinked one at the data date, 08:00).
fn finish_milestone_at(cal: &Calendar, t: NaiveDate) -> NaiveDate {
    if cal.slots.is_some() {
        if cal.is_work_day(t) || cal.is_work_day(prev(t)) {
            t
        } else {
            cal.snap_start(t)
        }
    } else {
        snap_finish_forward(cal, t)
    }
}

/// Schedule `s` with the critical path method, in half hours as P6 does
/// (see [`slots`]); part-day durations and lags keep P6's exact hours.
pub fn schedule(s: &Schedule) -> Result<ScheduleResult, CpmError> {
    if slots::fits(s) {
        let (v, ctx) = slots::to_slots(s);
        let r = run(&v, None, &mut |_, _, _, start, _| start)?;
        return Ok(slots::from_slots(s, r, &ctx));
    }
    run(s, None, &mut |_, _, _, start, _| start)
}

/// Ordering key for the forward pass: numeric keys (smaller first), then the
/// activity code.
pub(crate) type Priority = (Vec<i64>, String);

/// Decides where a remaining activity starts, given the earliest start its
/// logic and constraints allow (a working day) and its remaining duration in
/// working days. Plain CPM returns the start unchanged; resource leveling
/// may push it later.
pub(crate) type Placer<'a> =
    dyn FnMut(usize, &Activity, &Calendar, NaiveDate, i64) -> NaiveDate + 'a;

/// The CPM passes. With `priority`, the forward pass visits ready activities
/// in priority order (a serial schedule-generation scheme for leveling).
///
/// Level-of-effort and WBS-summary activities are left out of the logic
/// network: they are fitted around the other activities after each pass, so
/// they never drive anything and leveling never moves them.
pub(crate) fn run(
    s: &Schedule,
    priority: Option<&HashMap<ActivityId, Priority>>,
    place: &mut Placer<'_>,
) -> Result<ScheduleResult, CpmError> {
    let n = s.activities.len();
    let opts = s.options;
    let index: HashMap<ActivityId, usize> = s
        .activities
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();
    let mut warnings = Vec::new();
    let is_loe: Vec<bool> = s
        .activities
        .iter()
        .map(|a| a.kind == ActivityKind::LevelOfEffort)
        .collect();
    let is_wbs: Vec<bool> = s
        .activities
        .iter()
        .map(|a| a.kind == ActivityKind::WbsSummary)
        .collect();
    let summary = |i: usize| is_loe[i] || is_wbs[i];

    // Logic network: (relationship index, other activity index).
    // Links touching a level of effort are kept apart; links to a WBS
    // summary are ignored.
    let mut preds: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut succs: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut loe_links: Vec<(usize, usize, usize)> = Vec::new(); // (ri, pred, succ)
    for (ri, r) in s.relationships.iter().enumerate() {
        match (index.get(&r.predecessor), index.get(&r.successor)) {
            (Some(&p), Some(&q)) => {
                if is_wbs[p] || is_wbs[q] {
                    continue;
                }
                if is_loe[p] || is_loe[q] {
                    if !(is_loe[p] && is_loe[q]) {
                        loe_links.push((ri, p, q));
                    }
                    continue;
                }
                preds[q].push((ri, p));
                succs[p].push((ri, q));
            }
            _ => warnings.push(Warning::MissingActivity {
                predecessor: r.predecessor,
                successor: r.successor,
            }),
        }
    }

    // Topological order (Kahn). Anything left over sits on a loop.
    // With a priority, ready activities are taken best-first.
    let mut indeg: Vec<usize> = preds.iter().map(Vec::len).collect();
    let key = |i: usize| {
        priority
            .and_then(|p| p.get(&s.activities[i].id).cloned())
            .map(|k| (k, i))
    };
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut heap = BinaryHeap::new();
    let push = |i: usize, queue: &mut VecDeque<usize>, heap: &mut BinaryHeap<_>| match key(i) {
        Some(k) if priority.is_some() => heap.push(Reverse(k)),
        _ if priority.is_some() => {
            // Not prioritised: goes after all prioritised work at its turn.
            heap.push(Reverse(((vec![i64::MAX], String::new()), i)))
        }
        _ => queue.push_back(i),
    };
    for i in (0..n).filter(|&i| indeg[i] == 0) {
        push(i, &mut queue, &mut heap);
    }
    let mut order = Vec::with_capacity(n);
    loop {
        let i = match heap.pop() {
            Some(Reverse((_, i))) => i,
            None => match queue.pop_front() {
                Some(i) => i,
                None => break,
            },
        };
        order.push(i);
        for &(_, q) in &succs[i] {
            indeg[q] -= 1;
            if indeg[q] == 0 {
                push(q, &mut queue, &mut heap);
            }
        }
    }
    if order.len() < n {
        let looped = (0..n)
            .filter(|&i| indeg[i] > 0)
            .map(|i| s.activities[i].id)
            .collect();
        return Err(CpmError::Loop(looped));
    }

    let cals: Vec<&Calendar> = s.scheduling_calendars();
    let project_cal = s.default_calendar();
    let every_day = Calendar {
        id: u64::MAX,
        name: "24 hour".into(),
        work_week: [true; 7],
        hours_per_day: 24.0,
        exceptions: Default::default(),
        // In slot mode the 24-hour calendar works every slot of every day.
        slots: project_cal.slots.map(|sl| v6_core::calendar::Slots {
            from: 0,
            to: sl.per_day,
            ..sl
        }),
        work_times: None,
    };
    let lag_cal = |p: usize, q: usize| -> &Calendar {
        match opts.lag_calendar {
            LagCalendar::Successor => cals[q],
            LagCalendar::Predecessor => cals[p],
            LagCalendar::TwentyFourHour => &every_day,
            LagCalendar::ProjectDefault => project_cal,
        }
    };
    let data_date = s.project.data_date;
    let status: Vec<Status> = s.activities.iter().map(|a| a.status).collect();

    // ---------- Forward pass ----------
    let mut es = vec![data_date; n];
    let mut ef = vec![data_date; n];
    // Start of the remaining work (the data date or later for started work).
    let mut rs = vec![data_date; n];
    // Remaining duration in working days, as finally scheduled.
    let mut dur = vec![0i64; n];
    for &i in &order {
        let a = &s.activities[i];
        let cal = cals[i];
        let base_dur = match a.status {
            Status::InProgress => a.remaining_days,
            _ => a.duration_days,
        }
        .clamp(0, max_units(cal));
        dur[i] = base_dur;

        if a.status == Status::Completed {
            let start = a.actual_start.or(a.actual_finish).unwrap_or(data_date);
            es[i] = start;
            ef[i] = match a.actual_finish {
                Some(f) if a.kind == ActivityKind::StartMilestone => f,
                Some(f) => next(f),
                None => cal.add_work_days(start, a.duration_days.max(0)),
            };
            rs[i] = ef[i];
            dur[i] = 0;
            continue;
        }
        if summary(i) {
            continue; // Fitted in after the pass.
        }

        // Earliest start allowed by logic.
        let mut start = data_date;
        for &(ri, p) in &preds[i] {
            let r = &s.relationships[ri];
            let lc = lag_cal(p, i);
            let (anchor_start, ss_lag) = if opts.ss_lag_from_early_start
                && status[p] == Status::InProgress
                && r.lag_days > 0
            {
                let begun = s.activities[p].actual_start.unwrap_or(data_date);
                let used = lc.work_days_between(begun, data_date).max(0);
                (rs[p], (r.lag_days - used).max(0))
            } else {
                (es[p], r.lag_days)
            };
            let cand_start = match r.kind {
                RelType::FinishToStart => lc.add_work_days(ef[p], r.lag_days),
                RelType::StartToStart => lc.add_work_days(anchor_start, ss_lag),
                RelType::FinishToFinish | RelType::StartToFinish => {
                    let finish = if r.kind == RelType::FinishToFinish {
                        lc.add_work_days(ef[p], r.lag_days)
                    } else {
                        lc.add_work_days(anchor_start, ss_lag)
                    };
                    cal.add_work_days(snap_finish_forward(cal, finish), -base_dur)
                }
            };
            start = start.max(cand_start);
        }

        // Forward-pass constraints.
        let mut mandatory = None;
        for c in &a.constraints {
            let Some(date) = c.date else { continue };
            match c.kind {
                ConstraintKind::StartOnOrAfter | ConstraintKind::StartOn => start = start.max(date),
                ConstraintKind::FinishOnOrAfter | ConstraintKind::FinishOn => {
                    start = start.max(cal.add_work_days(next(date), -base_dur))
                }
                // On non-working time the early date moves to the next work.
                ConstraintKind::MandatoryStart => mandatory = Some(cal.snap_start(date)),
                ConstraintKind::MandatoryFinish => {
                    mandatory =
                        Some(cal.add_work_days(snap_finish_forward(cal, next(date)), -base_dur))
                }
                _ => {}
            }
        }
        // A predecessor in another project.
        if let Some(d) = s.external_dates(a.id).and_then(|e| e.early_start) {
            start = start.max(d);
        }
        if let Some(m) = mandatory {
            start = m;
        }
        let expected = a
            .expected_finish
            .filter(|_| opts.use_expected_finish && !a.kind.is_milestone())
            .map(|f| snap_finish_forward(cal, next(f)));

        if a.status == Status::InProgress {
            es[i] = a.actual_start.unwrap_or(data_date);
            let mut from = match opts.progress {
                ProgressLogic::RetainedLogic => start.max(data_date),
                ProgressLogic::ProgressOverride | ProgressLogic::ActualDates => data_date,
            };
            // Suspended now: nothing happens until the resume date.
            if let (Some(sus), Some(res)) = (a.suspend, a.resume)
                && sus <= data_date
                && res > data_date
            {
                from = from.max(res);
            }
            let resume = place(i, a, cal, cal.snap_start(from), base_dur);
            rs[i] = resume;
            ef[i] = if base_dur == 0 {
                snap_finish_forward(cal, resume)
            } else {
                cal.add_work_days(resume, base_dur)
            };
            // A suspension still to come splits the remaining work.
            if let (Some(sus), Some(res)) = (a.suspend, a.resume)
                && sus > resume
                && res > sus
            {
                let before = cal.work_days_between(resume, sus);
                if base_dur > before {
                    ef[i] = cal.add_work_days(cal.snap_start(res), base_dur - before);
                }
            }
            if let Some(x) = expected {
                ef[i] = x.max(resume);
            }
            dur[i] = cal.work_days_between(resume, ef[i]).max(0);
        } else {
            match a.kind {
                ActivityKind::FinishMilestone => {
                    es[i] = finish_milestone_at(cal, start);
                    ef[i] = es[i];
                }
                _ => {
                    es[i] = place(i, a, cal, cal.snap_start(start), base_dur);
                    ef[i] = if base_dur == 0 {
                        es[i]
                    } else {
                        cal.add_work_days(es[i], base_dur)
                    };
                    if let Some(x) = expected {
                        ef[i] = x.max(es[i]);
                        dur[i] = cal.work_days_between(es[i], ef[i]).max(0);
                    }
                }
            }
            rs[i] = es[i];
        }
    }

    let project_finish = (0..n)
        .filter(|&i| !summary(i))
        .map(|i| ef[i])
        .max()
        .unwrap_or(data_date);

    // Gap (working days of the successor's calendar) between where a
    // relationship lets the successor go and where it is.
    let gap_of = |ri: usize, p: usize, q: usize, es: &[NaiveDate], ef: &[NaiveDate]| -> i64 {
        let r = &s.relationships[ri];
        let lc = lag_cal(p, q);
        let scal = cals[q];
        let (from, to) = match r.kind {
            RelType::FinishToStart => (lc.add_work_days(ef[p], r.lag_days), es[q]),
            RelType::StartToStart => (lc.add_work_days(es[p], r.lag_days), es[q]),
            RelType::FinishToFinish => (lc.add_work_days(ef[p], r.lag_days), ef[q]),
            RelType::StartToFinish => (lc.add_work_days(es[p], r.lag_days), ef[q]),
        };
        scal.work_days_between(from, to)
    };

    // As late as possible: use up free float, latest successors first.
    for &i in order.iter().rev() {
        let a = &s.activities[i];
        if a.status != Status::NotStarted
            || summary(i)
            || !a
                .constraints
                .iter()
                .any(|c| c.kind == ConstraintKind::AsLateAsPossible)
        {
            continue;
        }
        let cal = cals[i];
        let room = succs[i]
            .iter()
            .map(|&(ri, q)| gap_of(ri, i, q, &es, &ef))
            .min()
            .unwrap_or_else(|| cal.work_days_between(ef[i], project_finish));
        if room > 0 {
            es[i] = cal.add_work_days(es[i], room);
            es[i] = cal.snap_start(es[i]);
            ef[i] = if dur[i] == 0 {
                if a.kind == ActivityKind::FinishMilestone {
                    finish_milestone_at(cal, es[i])
                } else {
                    es[i]
                }
            } else {
                cal.add_work_days(es[i], dur[i])
            };
            rs[i] = es[i];
        }
    }

    // Level of effort: from the earliest date linked to its start to the
    // latest date linked to its finish.
    // The level-of-effort links of each activity.
    let mut loe_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, &(_, p, q)) in loe_links.iter().enumerate() {
        loe_of[q].push(k);
        if p != q {
            loe_of[p].push(k);
        }
    }
    let loe_span = |i: usize, st: &[NaiveDate], fi: &[NaiveDate]| {
        let mut starts = Vec::new();
        let mut finishes = Vec::new();
        for &(ri, p, q) in loe_of[i].iter().map(|&k| &loe_links[k]) {
            let r = &s.relationships[ri];
            if q == i {
                let lc = lag_cal(p, q);
                match r.kind {
                    RelType::FinishToStart => starts.push(lc.add_work_days(fi[p], r.lag_days)),
                    RelType::StartToStart => starts.push(lc.add_work_days(st[p], r.lag_days)),
                    RelType::FinishToFinish => finishes.push(lc.add_work_days(fi[p], r.lag_days)),
                    RelType::StartToFinish => finishes.push(lc.add_work_days(st[p], r.lag_days)),
                }
            } else if p == i {
                let lc = lag_cal(p, q);
                match r.kind {
                    RelType::StartToStart => starts.push(lc.add_work_days(st[q], -r.lag_days)),
                    RelType::StartToFinish => starts.push(lc.add_work_days(fi[q], -r.lag_days)),
                    RelType::FinishToStart => finishes.push(lc.add_work_days(st[q], -r.lag_days)),
                    RelType::FinishToFinish => finishes.push(lc.add_work_days(fi[q], -r.lag_days)),
                }
            }
        }
        (starts.into_iter().min(), finishes.into_iter().max())
    };
    // Activities below each WBS summary's element (including the element
    // itself), found by walking down the WBS tree once per summary.
    let wbs_members: Vec<Vec<usize>> = if is_wbs.iter().any(|&w| w) {
        let mut children: HashMap<u64, Vec<u64>> = HashMap::new();
        for w in &s.wbs {
            if let Some(p) = w.parent {
                children.entry(p).or_default().push(w.id);
            }
        }
        let mut in_wbs: HashMap<u64, Vec<usize>> = HashMap::new();
        for (j, a) in s.activities.iter().enumerate() {
            if let (false, Some(w)) = (is_wbs[j], a.wbs) {
                in_wbs.entry(w).or_default().push(j);
            }
        }
        (0..n)
            .map(|i| {
                let (true, Some(top)) = (is_wbs[i], s.activities[i].wbs) else {
                    return Vec::new();
                };
                let mut members = Vec::new();
                let mut seen = std::collections::HashSet::new();
                let mut stack = vec![top];
                while let Some(w) = stack.pop() {
                    if !seen.insert(w) {
                        continue;
                    }
                    members.extend(in_wbs.get(&w).into_iter().flatten().copied());
                    stack.extend(children.get(&w).into_iter().flatten().copied());
                }
                members.sort_unstable();
                members
            })
            .collect()
    } else {
        vec![Vec::new(); n]
    };

    let fit_summaries = |es: &mut [NaiveDate], ef: &mut [NaiveDate], late: bool| {
        for i in (0..n).filter(|&i| is_loe[i]) {
            if status[i] == Status::Completed {
                continue;
            }
            let cal = cals[i];
            let (st, fi) = loe_span(i, es, ef);
            let mut start = st.or(fi).unwrap_or(data_date);
            let mut finish = fi.unwrap_or(start);
            if status[i] == Status::InProgress {
                if !late {
                    start = s.activities[i].actual_start.unwrap_or(data_date);
                }
                finish = finish.max(cal.snap_start(data_date));
            } else {
                start = cal.snap_start(start.max(data_date));
            }
            finish = if late {
                cal.snap_finish(finish)
            } else {
                snap_finish_forward(cal, finish)
            };
            es[i] = start;
            ef[i] = finish.max(start);
        }
        for i in (0..n).filter(|&i| is_wbs[i]) {
            if status[i] == Status::Completed {
                continue;
            }
            let m = &wbs_members[i];
            es[i] = m.iter().map(|&j| es[j]).min().unwrap_or(data_date);
            ef[i] = m.iter().map(|&j| ef[j]).max().unwrap_or(es[i]).max(es[i]);
        }
    };
    fit_summaries(&mut es, &mut ef, false);
    for i in (0..n).filter(|&i| summary(i) && status[i] != Status::Completed) {
        dur[i] = cals[i].work_days_between(es[i], ef[i]).max(0);
        rs[i] = if status[i] == Status::InProgress {
            cals[i].snap_start(data_date)
        } else {
            es[i]
        };
    }

    // ---------- Backward pass ----------
    let late_anchor = s.project.must_finish_by.map(next).unwrap_or(project_finish);
    let mut ls = vec![late_anchor; n];
    let mut lf = vec![late_anchor; n];
    // Late start of the remaining work (before clamping to the actual start).
    let mut rls = vec![late_anchor; n];
    for &i in order.iter().rev() {
        let a = &s.activities[i];
        let cal = cals[i];
        if a.status == Status::Completed {
            ls[i] = es[i];
            lf[i] = ef[i];
            rls[i] = ef[i];
            continue;
        }
        if summary(i) {
            continue;
        }
        let d = dur[i];

        let mut finish = if succs[i].is_empty() && opts.open_ended_critical {
            ef[i]
        } else {
            late_anchor
        };
        for &(ri, q) in &succs[i] {
            // Under progress override a started successor no longer follows
            // logic, so it doesn't hold back its predecessors either (P6).
            if status[q] == Status::InProgress && opts.progress != ProgressLogic::RetainedLogic {
                continue;
            }
            let r = &s.relationships[ri];
            let lc = lag_cal(i, q);
            let cand_finish = match r.kind {
                RelType::FinishToStart => lc.add_work_days(ls[q], -r.lag_days),
                RelType::FinishToFinish => lc.add_work_days(lf[q], -r.lag_days),
                RelType::StartToStart | RelType::StartToFinish => {
                    let anchor = if r.kind == RelType::StartToStart {
                        rls[q].max(ls[q])
                    } else {
                        lf[q]
                    };
                    let latest_start = snap_start_back(cal, lc.add_work_days(anchor, -r.lag_days));
                    if d == 0 {
                        latest_start
                    } else {
                        cal.add_work_days(latest_start, d)
                    }
                }
            };
            finish = finish.min(cand_finish);
        }

        let mut mand_start = None;
        let mut mand_finish = None;
        for c in &a.constraints {
            let Some(date) = c.date else { continue };
            match c.kind {
                ConstraintKind::StartOnOrBefore | ConstraintKind::StartOn => {
                    finish = finish.min(if d == 0 {
                        date
                    } else {
                        cal.add_work_days(date, d)
                    })
                }
                ConstraintKind::FinishOnOrBefore | ConstraintKind::FinishOn => {
                    finish = finish.min(next(date))
                }
                // On non-working time the late date moves back to work.
                ConstraintKind::MandatoryStart => mand_start = Some(snap_start_back(cal, date)),
                ConstraintKind::MandatoryFinish => {
                    mand_finish = Some(next(snap_start_back(cal, date)))
                }
                _ => {}
            }
        }
        // A successor in another project.
        if let Some(d) = s.external_dates(a.id).and_then(|e| e.late_finish) {
            finish = finish.min(next(d));
        }

        match a.kind {
            ActivityKind::StartMilestone if a.status == Status::NotStarted => {
                ls[i] = snap_start_back(cal, finish);
                lf[i] = ls[i];
            }
            _ => {
                lf[i] = if d == 0 {
                    finish
                } else {
                    cal.snap_finish(finish)
                };
                ls[i] = if d == 0 {
                    lf[i]
                } else {
                    cal.add_work_days(lf[i], -d)
                };
            }
        }
        if let Some(m) = mand_start {
            ls[i] = m;
            lf[i] = if d == 0 { m } else { cal.add_work_days(m, d) };
        }
        if let Some(m) = mand_finish {
            lf[i] = m;
            ls[i] = if d == 0 { m } else { cal.add_work_days(m, -d) };
        }
        rls[i] = ls[i];
        if a.status == Status::InProgress {
            // The actual start stays; late start refers to the remaining work.
            ls[i] = ls[i].max(es[i]);
        }
    }
    fit_summaries(&mut ls, &mut lf, true);
    for i in (0..n).filter(|&i| summary(i) && status[i] != Status::Completed) {
        rls[i] = ls[i];
        if status[i] == Status::InProgress {
            ls[i] = ls[i].max(es[i]);
        }
    }

    // ---------- Float, display dates, relationship gaps ----------
    let mut relationship_gaps = vec![None; s.relationships.len()];
    let mut gap_at = |ri: usize, p: usize, q: usize| {
        let gap = gap_of(ri, p, q, &es, &ef);
        // Started successors began on actuals, not logic.
        relationship_gaps[ri] = Some(if status[q] == Status::NotStarted && !summary(q) {
            gap
        } else {
            gap.max(0)
        });
    };
    for (i, out) in succs.iter().enumerate() {
        for &(ri, q) in out {
            gap_at(ri, i, q);
        }
    }
    for &(ri, p, q) in &loe_links {
        gap_at(ri, p, q);
    }

    let mut total_floats: Vec<Option<i64>> = vec![None; n];
    for i in 0..n {
        let a = &s.activities[i];
        if a.status == Status::Completed {
            continue;
        }
        let cal = cals[i];
        let start_float = cal.work_days_between(rs[i], rls[i]);
        let finish_float = cal.work_days_between(ef[i], lf[i]);
        total_floats[i] = Some(match a.kind {
            ActivityKind::StartMilestone => start_float,
            ActivityKind::FinishMilestone => finish_float,
            _ => match opts.float {
                FloatKind::Start => start_float,
                FloatKind::Finish => finish_float,
                FloatKind::Smallest => start_float.min(finish_float),
            },
        });
    }

    let critical: Vec<bool> = match opts.critical {
        // Float is counted in each activity's own working days.
        CriticalBy::TotalFloat(limit) => total_floats
            .iter()
            .map(|tf| tf.is_some_and(|t| t as f64 <= limit + 1e-9))
            .collect(),
        CriticalBy::LongestPath => {
            // Finish at the project finish, then follow driving links back.
            let mut on = vec![false; n];
            let mut stack: Vec<usize> = (0..n)
                .filter(|&i| !summary(i) && ef[i] == project_finish)
                .collect();
            while let Some(i) = stack.pop() {
                if on[i] {
                    continue;
                }
                on[i] = true;
                for &(ri, p) in &preds[i] {
                    if relationship_gaps[ri] == Some(0) {
                        stack.push(p);
                    }
                }
            }
            (0..n)
                .map(|i| on[i] && status[i] != Status::Completed)
                .collect()
        }
    };

    let mut activities = HashMap::with_capacity(n);
    for i in 0..n {
        let a = &s.activities[i];
        let cal = cals[i];
        let completed = a.status == Status::Completed;
        let total_float = total_floats[i];
        let free_float = (!completed).then(|| {
            let mut out: Vec<i64> = succs[i]
                .iter()
                .filter_map(|&(ri, _)| relationship_gaps[ri])
                .collect();
            if is_loe[i] {
                out.extend(
                    loe_links
                        .iter()
                        .filter(|l| l.1 == i)
                        .filter_map(|l| relationship_gaps[l.0]),
                );
            }
            out.into_iter()
                .min()
                .unwrap_or_else(|| cal.work_days_between(ef[i], late_anchor))
        });
        if let Some(tf) = total_float.filter(|&tf| tf < 0) {
            warnings.push(Warning::NegativeFloat(a.id, tf));
        }
        if !completed && !summary(i) {
            if preds[i].is_empty() && a.kind != ActivityKind::StartMilestone {
                warnings.push(Warning::OpenStart(a.id));
            }
            if succs[i].is_empty() && a.kind != ActivityKind::FinishMilestone {
                warnings.push(Warning::OpenFinish(a.id));
            }
        }

        let inclusive_finish = |t: NaiveDate| cal.last_work_day(t);
        let (start, finish, late_start_date, late_finish_date) = match a.kind {
            ActivityKind::StartMilestone => (es[i], es[i], ls[i], ls[i]),
            // In slot mode a milestone's instant is already its date.
            ActivityKind::FinishMilestone if cal.slots.is_some() => {
                let at = |t: NaiveDate| {
                    if cal.is_work_day(t) || cal.is_work_day(prev(t)) {
                        t
                    } else {
                        cal.snap_finish(t)
                    }
                };
                (at(ef[i]), at(ef[i]), at(lf[i]), at(lf[i]))
            }
            ActivityKind::FinishMilestone => {
                let f = inclusive_finish(ef[i]);
                let lf_d = inclusive_finish(lf[i]);
                (f, f, lf_d, lf_d)
            }
            _ if ef[i] == es[i] => (es[i], es[i], ls[i], ls[i]),
            _ => (
                es[i],
                inclusive_finish(ef[i]),
                ls[i],
                inclusive_finish(lf[i]),
            ),
        };
        let (start, finish) = if completed {
            (
                a.actual_start.unwrap_or(start),
                a.actual_finish.unwrap_or(finish),
            )
        } else {
            (start, finish)
        };

        activities.insert(
            a.id,
            ActivityResult {
                early_start: es[i],
                early_finish: ef[i],
                late_start: ls[i],
                late_finish: lf[i],
                start,
                finish,
                late_start_date,
                late_finish_date,
                total_float,
                free_float,
                total_float_exact: total_float.map(|f| f as f64),
                critical: critical[i],
            },
        );
    }

    Ok(ScheduleResult {
        activities,
        relationship_gaps,
        project_finish,
        project_finish_date: project_cal.last_work_day(project_finish),
        warnings,
    })
}

#[cfg(test)]
mod tests;
