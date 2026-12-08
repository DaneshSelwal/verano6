//! Schedule health checks.
//!
//! The usual warning signs planners look for: missing logic, constraints,
//! long durations, lags and float, non finish-to-start links, negative lags,
//! progress dates on the wrong side of the data date, work with no resource,
//! and negative float. Each check counts the activities (or relationships)
//! that fail it and compares the share with a target percentage.

use crate::ScheduleResult;
use std::collections::HashSet;
use v6_core::{ActivityKind, ConstraintKind, RelType, Schedule, Status};

/// What a check counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Activities,
    Relationships,
}

/// Which way the target works.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Target {
    /// Pass when at most this percent fail.
    AtMost(f64),
    /// Pass when at least this percent meet the check (used for the share of
    /// finish-to-start links).
    AtLeast(f64),
}

#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub description: String,
    pub subject: Subject,
    pub target: Target,
    /// Number of activities or relationships checked.
    pub checked: usize,
    /// Activities that fail (for relationship checks, the successors).
    pub failing: Vec<u64>,
    /// Number of relationships that fail (relationship checks only).
    pub failing_links: usize,
}

impl Check {
    pub fn failed_count(&self) -> usize {
        match self.subject {
            Subject::Activities => self.failing.len(),
            Subject::Relationships => self.failing_links,
        }
    }

    /// Share of items failing, in percent.
    pub fn percent(&self) -> f64 {
        if self.checked == 0 {
            0.0
        } else {
            self.failed_count() as f64 * 100.0 / self.checked as f64
        }
    }

    pub fn passed(&self) -> bool {
        match self.target {
            Target::AtMost(t) => self.percent() <= t + 1e-9,
            Target::AtLeast(t) => 100.0 - self.percent() >= t - 1e-9 || self.checked == 0,
        }
    }
}

/// Limits used by the checks, in working days.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    pub long_duration: i64,
    pub long_lag: i64,
    pub large_float: i64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            long_duration: 44,
            long_lag: 44,
            large_float: 44,
        }
    }
}

/// Run every check on a calculated schedule.
pub fn check_schedule(s: &Schedule, r: &ScheduleResult, t: Thresholds) -> Vec<Check> {
    let dd = s.project.data_date;
    // Remaining work that takes part in the network.
    let open: Vec<_> = s
        .activities
        .iter()
        .filter(|a| {
            a.status != Status::Completed
                && !matches!(
                    a.kind,
                    ActivityKind::LevelOfEffort | ActivityKind::WbsSummary
                )
        })
        .collect();
    let with_pred: HashSet<u64> = s.relationships.iter().map(|r| r.successor).collect();
    let with_succ: HashSet<u64> = s.relationships.iter().map(|r| r.predecessor).collect();
    let resourced: HashSet<u64> = s.assignments.iter().map(|x| x.activity).collect();
    let has_pred = |id| with_pred.contains(&id);
    let has_succ = |id| with_succ.contains(&id);
    let ids = |f: &dyn Fn(&v6_core::Activity) -> bool| -> Vec<u64> {
        open.iter().filter(|a| f(a)).map(|a| a.id).collect()
    };
    let act = |name, description: String, target, failing: Vec<u64>| Check {
        name,
        description,
        subject: Subject::Activities,
        target,
        checked: open.len(),
        failing,
        failing_links: 0,
    };
    let links = |name, description: String, target, f: &dyn Fn(&v6_core::Relationship) -> bool| {
        let bad: Vec<_> = s.relationships.iter().filter(|r| f(r)).collect();
        let mut failing: Vec<u64> = bad.iter().map(|r| r.successor).collect();
        failing.sort_unstable();
        failing.dedup();
        Check {
            name,
            description,
            subject: Subject::Relationships,
            target,
            checked: s.relationships.len(),
            failing,
            failing_links: bad.len(),
        }
    };
    let is_hard = |k: ConstraintKind| {
        matches!(
            k,
            ConstraintKind::MandatoryStart | ConstraintKind::MandatoryFinish
        )
    };
    let tf = |id| r.activities.get(&id).and_then(|x| x.total_float);

    vec![
        act(
            "Logic",
            "Activities missing a predecessor or a successor".into(),
            Target::AtMost(5.0),
            ids(&|a| {
                (!has_pred(a.id) && a.kind != ActivityKind::StartMilestone)
                    || (!has_succ(a.id) && a.kind != ActivityKind::FinishMilestone)
            }),
        ),
        act(
            "Hard constraints",
            "Mandatory start or finish constraints, which override logic".into(),
            Target::AtMost(5.0),
            ids(&|a| a.constraints.iter().any(|c| is_hard(c.kind))),
        ),
        act(
            "Soft constraints",
            "Other constraints, which keep logic but can distort float".into(),
            Target::AtMost(5.0),
            ids(&|a| a.constraints.iter().any(|c| !is_hard(c.kind))),
        ),
        act(
            "Large durations",
            format!("Remaining duration over {} working days", t.long_duration),
            Target::AtMost(5.0),
            ids(&|a| {
                let d = if a.status == Status::InProgress {
                    a.remaining_days
                } else {
                    a.duration_days
                };
                d > t.long_duration
            }),
        ),
        links(
            "Long lags",
            format!("Relationships with a lag over {} working days", t.long_lag),
            Target::AtMost(5.0),
            &|l| l.lag_days > t.long_lag,
        ),
        act(
            "Large float",
            format!("Total float over {} working days", t.large_float),
            Target::AtMost(5.0),
            ids(&|a| tf(a.id).is_some_and(|f| f > t.large_float)),
        ),
        links(
            "Relationship types",
            "Relationships that are not finish-to-start (most should be)".into(),
            Target::AtLeast(90.0),
            &|l| l.kind != RelType::FinishToStart,
        ),
        links(
            "Lags",
            "Relationships with a positive lag".into(),
            Target::AtMost(5.0),
            &|l| l.lag_days > 0,
        ),
        links(
            "Negative lags",
            "Relationships with a negative lag (leads)".into(),
            Target::AtMost(0.0),
            &|l| l.lag_days < 0,
        ),
        Check {
            checked: s.activities.len(),
            ..act(
                "Invalid progress dates",
                "Actual dates after the data date, or unstarted work planned before it".into(),
                Target::AtMost(0.0),
                s.activities
                    .iter()
                    .filter(|a| {
                        let actual_late = a.actual_start.is_some_and(|d| d >= dd)
                            || a.actual_finish.is_some_and(|d| d >= dd);
                        let planned_early = a.status == Status::NotStarted
                            && r.activities.get(&a.id).is_some_and(|x| x.start < dd);
                        actual_late || planned_early
                    })
                    .map(|a| a.id)
                    .collect(),
            )
        },
        act(
            "Resource / cost",
            "Activities with no resource assigned".into(),
            Target::AtMost(0.0),
            ids(&|a| !a.kind.is_milestone() && !resourced.contains(&a.id)),
        ),
        act(
            "Negative float",
            "Activities with total float below zero".into(),
            Target::AtMost(0.0),
            ids(&|a| tf(a.id).is_some_and(|f| f < 0)),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule;
    use chrono::NaiveDate;
    use v6_core::{Activity, Constraint, Project, Relationship};

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn counts_failures_against_targets() {
        let mut s = Schedule::new(Project {
            id: 1,
            code: "T".into(),
            name: "T".into(),
            data_date: d("2026-01-05"),
            default_calendar: None,
            must_finish_by: None,
        });
        let mut b = Activity::new(2, "B", "B", 60);
        b.constraints.push(Constraint {
            kind: ConstraintKind::MandatoryStart,
            date: Some(d("2026-01-12")),
        });
        s.activities.extend([Activity::new(1, "A", "A", 5), b]);
        s.relationships.push(Relationship {
            predecessor: 1,
            successor: 2,
            kind: RelType::StartToStart,
            lag_days: -2,
        });
        let r = schedule(&s).unwrap();
        let c = check_schedule(&s, &r, Thresholds::default());
        let get = |n: &str| c.iter().find(|x| x.name == n).unwrap();
        assert_eq!(get("Logic").failing, vec![1, 2]);
        assert_eq!(get("Hard constraints").failing, vec![2]);
        assert!(!get("Hard constraints").passed());
        assert_eq!(get("Large durations").failing, vec![2]);
        assert_eq!(get("Negative lags").failing_links, 1);
        assert!(!get("Relationship types").passed());
        assert_eq!(get("Resource / cost").failing.len(), 2);
        assert!(get("Long lags").passed());
    }
}
