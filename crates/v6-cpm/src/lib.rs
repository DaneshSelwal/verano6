//! Critical path method (CPM) scheduler for Verano 6.
//!
//! Standard textbook CPM: a forward pass for early dates, a backward pass for
//! late dates, total float = late finish − early finish, free float = the
//! slack before the earliest successor is affected. Supports FS/SS/FF/SF
//! relationships with positive or negative lags, per-activity calendars,
//! constraints, and progress (actual dates, remaining duration) against a
//! data date. Instants follow the convention in `v6_core`: start-of-day, with
//! exclusive finishes.

pub mod compare;
pub mod level;

use chrono::NaiveDate;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use v6_core::calendar::{next, prev};
use v6_core::{
    Activity, ActivityId, ActivityKind, Calendar, ConstraintKind, RelType, Schedule, Status,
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

/// Latest working-day start at or before `t`.
fn snap_start_back(cal: &Calendar, t: NaiveDate) -> NaiveDate {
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
    let mut d = t;
    for _ in 0..366 * 50 {
        if cal.is_work_day(prev(d)) {
            return d;
        }
        d = next(d);
    }
    t
}

pub fn schedule(s: &Schedule) -> Result<ScheduleResult, CpmError> {
    run(s, None, &mut |_, _, _, start, _| start)
}

/// Ordering key for the forward pass: (late start, total float, early start, code).
pub(crate) type Priority = (NaiveDate, i64, NaiveDate, String);

/// Decides where a remaining activity starts, given the earliest start its
/// logic and constraints allow (a working day) and its remaining duration in
/// working days. Plain CPM returns the start unchanged; resource leveling
/// may push it later.
pub(crate) type Placer<'a> =
    dyn FnMut(usize, &Activity, &Calendar, NaiveDate, i64) -> NaiveDate + 'a;

/// The CPM passes. With `priority`, the forward pass visits ready activities
/// in priority order (a serial schedule-generation scheme for leveling).
pub(crate) fn run(
    s: &Schedule,
    priority: Option<&HashMap<ActivityId, Priority>>,
    place: &mut Placer<'_>,
) -> Result<ScheduleResult, CpmError> {
    let n = s.activities.len();
    let index: HashMap<ActivityId, usize> = s
        .activities
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();
    let mut warnings = Vec::new();

    // Adjacency: (relationship index, other activity index).
    let mut preds: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    let mut succs: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (ri, r) in s.relationships.iter().enumerate() {
        match (index.get(&r.predecessor), index.get(&r.successor)) {
            (Some(&p), Some(&q)) => {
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
            heap.push(Reverse((
                (NaiveDate::MAX, i64::MAX, NaiveDate::MAX, String::new()),
                i,
            )))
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

    let cals: Vec<&Calendar> = s.activities.iter().map(|a| s.calendar_for(a)).collect();
    let data_date = s.project.data_date;

    // ---------- Forward pass ----------
    let mut es = vec![data_date; n];
    let mut ef = vec![data_date; n];
    for &i in &order {
        let a = &s.activities[i];
        let cal = cals[i];
        let dur = match a.status {
            Status::InProgress => a.remaining_days.max(0),
            _ => a.duration_days.max(0),
        };

        if a.status == Status::Completed {
            let start = a.actual_start.or(a.actual_finish).unwrap_or(data_date);
            es[i] = start;
            ef[i] = match a.actual_finish {
                Some(f) if a.kind == ActivityKind::StartMilestone => f,
                Some(f) => next(f),
                None => cal.add_work_days(start, a.duration_days.max(0)),
            };
            continue;
        }

        // Earliest start allowed by logic.
        let mut start = data_date;
        for &(ri, p) in &preds[i] {
            let r = &s.relationships[ri];
            let cand_start = match r.kind {
                RelType::FinishToStart => cal.add_work_days(ef[p], r.lag_days),
                RelType::StartToStart => cal.add_work_days(es[p], r.lag_days),
                RelType::FinishToFinish | RelType::StartToFinish => {
                    let anchor = if r.kind == RelType::FinishToFinish {
                        ef[p]
                    } else {
                        es[p]
                    };
                    let finish = snap_finish_forward(cal, cal.add_work_days(anchor, r.lag_days));
                    cal.add_work_days(finish, -dur)
                }
            };
            start = start.max(cand_start);
        }

        // Forward-pass constraints.
        let mut mandatory = None;
        for c in &a.constraints {
            let Some(date) = c.date else {
                if c.kind == ConstraintKind::AsLateAsPossible {
                    warnings.push(Warning::Unsupported(
                        a.id,
                        "as-late-as-possible constraint is ignored",
                    ));
                }
                continue;
            };
            match c.kind {
                ConstraintKind::StartOnOrAfter | ConstraintKind::StartOn => start = start.max(date),
                ConstraintKind::FinishOnOrAfter | ConstraintKind::FinishOn => {
                    start = start.max(cal.add_work_days(next(date), -dur))
                }
                ConstraintKind::MandatoryStart => mandatory = Some(date),
                ConstraintKind::MandatoryFinish => {
                    mandatory = Some(cal.add_work_days(next(date), -dur))
                }
                _ => {}
            }
        }
        if let Some(m) = mandatory {
            start = m;
        }

        if a.status == Status::InProgress {
            es[i] = a.actual_start.unwrap_or(data_date);
            let resume = place(i, a, cal, cal.snap_start(start.max(data_date)), dur);
            ef[i] = cal.add_work_days(resume, dur);
            if dur == 0 {
                ef[i] = snap_finish_forward(cal, resume);
            }
        } else {
            match a.kind {
                ActivityKind::FinishMilestone => {
                    es[i] = snap_finish_forward(cal, start);
                    ef[i] = es[i];
                }
                _ => {
                    es[i] = place(i, a, cal, cal.snap_start(start), dur);
                    ef[i] = if dur == 0 {
                        es[i]
                    } else {
                        cal.add_work_days(es[i], dur)
                    };
                }
            }
        }
        if matches!(
            a.kind,
            ActivityKind::LevelOfEffort | ActivityKind::WbsSummary
        ) {
            warnings.push(Warning::Unsupported(
                a.id,
                "scheduled as an ordinary task in this version",
            ));
        }
    }

    let project_finish = (0..n).map(|i| ef[i]).max().unwrap_or(data_date);

    // ---------- Backward pass ----------
    let mut ls = vec![project_finish; n];
    let mut lf = vec![project_finish; n];
    for &i in order.iter().rev() {
        let a = &s.activities[i];
        let cal = cals[i];
        if a.status == Status::Completed {
            ls[i] = es[i];
            lf[i] = ef[i];
            continue;
        }
        let dur = match a.status {
            Status::InProgress => a.remaining_days.max(0),
            _ => a.duration_days.max(0),
        };

        let mut finish = project_finish;
        for &(ri, q) in &succs[i] {
            let r = &s.relationships[ri];
            let scal = cals[q];
            let cand_finish = match r.kind {
                RelType::FinishToStart => scal.add_work_days(ls[q], -r.lag_days),
                RelType::FinishToFinish => scal.add_work_days(lf[q], -r.lag_days),
                RelType::StartToStart | RelType::StartToFinish => {
                    let anchor = if r.kind == RelType::StartToStart {
                        ls[q]
                    } else {
                        lf[q]
                    };
                    let latest_start =
                        snap_start_back(cal, scal.add_work_days(anchor, -r.lag_days));
                    if dur == 0 {
                        latest_start
                    } else {
                        cal.add_work_days(latest_start, dur)
                    }
                }
            };
            finish = finish.min(cand_finish);
        }

        let mut mandatory = None;
        for c in &a.constraints {
            let Some(date) = c.date else { continue };
            match c.kind {
                ConstraintKind::StartOnOrBefore | ConstraintKind::StartOn => {
                    finish = finish.min(if dur == 0 {
                        date
                    } else {
                        cal.add_work_days(date, dur)
                    })
                }
                ConstraintKind::FinishOnOrBefore | ConstraintKind::FinishOn => {
                    finish = finish.min(next(date))
                }
                ConstraintKind::MandatoryStart => {
                    mandatory = Some(if dur == 0 {
                        date
                    } else {
                        cal.add_work_days(date, dur)
                    })
                }
                ConstraintKind::MandatoryFinish => mandatory = Some(next(date)),
                _ => {}
            }
        }
        if let Some(m) = mandatory {
            finish = m;
        }

        match a.kind {
            ActivityKind::StartMilestone if a.status == Status::NotStarted => {
                ls[i] = snap_start_back(cal, finish);
                lf[i] = ls[i];
            }
            _ => {
                lf[i] = if dur == 0 {
                    finish
                } else {
                    cal.snap_finish(finish)
                };
                ls[i] = if dur == 0 {
                    lf[i]
                } else {
                    cal.add_work_days(lf[i], -dur)
                };
            }
        }
        if a.status == Status::InProgress {
            // The actual start stays; late start refers to the remaining work.
            ls[i] = ls[i].max(es[i]);
        }
    }

    // ---------- Float, display dates, relationship gaps ----------
    let mut relationship_gaps = vec![None; s.relationships.len()];
    for (ri, r) in s.relationships.iter().enumerate() {
        let (Some(&p), Some(&q)) = (index.get(&r.predecessor), index.get(&r.successor)) else {
            continue;
        };
        let scal = cals[q];
        let gap = match r.kind {
            RelType::FinishToStart => {
                scal.work_days_between(scal.add_work_days(ef[p], r.lag_days), es[q])
            }
            RelType::StartToStart => {
                scal.work_days_between(scal.add_work_days(es[p], r.lag_days), es[q])
            }
            RelType::FinishToFinish => {
                scal.work_days_between(scal.add_work_days(ef[p], r.lag_days), ef[q])
            }
            RelType::StartToFinish => {
                scal.work_days_between(scal.add_work_days(es[p], r.lag_days), ef[q])
            }
        };
        // Completed or in-progress successors started on actuals, not logic.
        relationship_gaps[ri] = Some(if s.activities[q].status == Status::NotStarted {
            gap
        } else {
            gap.max(0)
        });
    }

    let mut activities = HashMap::with_capacity(n);
    for i in 0..n {
        let a = &s.activities[i];
        let cal = cals[i];
        let completed = a.status == Status::Completed;
        let total_float = (!completed).then(|| match a.kind {
            ActivityKind::StartMilestone => cal.work_days_between(es[i], ls[i]),
            _ => cal.work_days_between(ef[i], lf[i]),
        });
        let free_float = (!completed).then(|| {
            succs[i]
                .iter()
                .filter_map(|&(ri, _)| relationship_gaps[ri])
                .min()
                .unwrap_or_else(|| cal.work_days_between(ef[i], project_finish))
        });
        if let Some(tf) = total_float.filter(|&tf| tf < 0) {
            warnings.push(Warning::NegativeFloat(a.id, tf));
        }
        if !completed && preds[i].is_empty() && a.kind != ActivityKind::StartMilestone {
            warnings.push(Warning::OpenStart(a.id));
        }
        if !completed && succs[i].is_empty() && a.kind != ActivityKind::FinishMilestone {
            warnings.push(Warning::OpenFinish(a.id));
        }

        let inclusive_finish = |t: NaiveDate| cal.last_work_day(t);
        let (start, finish, late_start_date, late_finish_date) = match a.kind {
            ActivityKind::StartMilestone => (es[i], es[i], ls[i], ls[i]),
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
                critical: total_float.is_some_and(|tf| tf <= 0),
            },
        );
    }

    let finish_cal = s
        .calendars
        .first()
        .cloned()
        .unwrap_or_else(|| Calendar::standard(0));
    Ok(ScheduleResult {
        activities,
        relationship_gaps,
        project_finish,
        project_finish_date: finish_cal.last_work_day(project_finish),
        warnings,
    })
}

#[cfg(test)]
mod tests;
