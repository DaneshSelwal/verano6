//! Resource usage and resource leveling.
//!
//! Leveling uses the standard serial schedule-generation scheme. Activities
//! are placed one at a time in priority order (the chosen priorities, then
//! late start, total float, early start and ID), each only after all of its
//! predecessors. An
//! activity starts at the earliest working day that its logic allows *and*
//! where every levelled resource it uses stays within its daily limit for
//! the whole duration. Started work and mandatory-constrained activities are
//! never moved; they just use up capacity.
//!
//! After leveling, the backward pass keeps the leveled order: each activity
//! that leveling delayed is treated as following the activity on the same
//! resource that freed it up, so late dates and float reflect leveling (as in
//! P6).

use crate::{CpmError, Priority, ScheduleResult, run, schedule};
use chrono::{Datelike, NaiveDate};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use v6_core::calendar::next;
use v6_core::{
    Activity, ActivityId, Calendar, ConstraintKind, LevelKey, RelType, Relationship, ResourceId,
    Schedule, Status,
};

/// Units used per resource per day.
pub type Usage = HashMap<ResourceId, BTreeMap<NaiveDate, f64>>;

const EPS: f64 = 1e-9;
/// Give up searching for a slot after this many days and report the activity.
const MAX_SHIFT_DAYS: usize = 3650;

/// Leveling settings (stored with the schedule as `Schedule::level`).
pub type LevelOptions = v6_core::LevelSettings;

#[derive(Debug, Clone, PartialEq)]
pub struct Overload {
    pub resource: ResourceId,
    pub date: NaiveDate,
    pub demand: f64,
    pub limit: f64,
}

#[derive(Debug, Clone, Default)]
pub struct LevelReport {
    /// Activities moved later, with the delay in working days.
    pub delayed: Vec<(ActivityId, i64)>,
    /// Activities that could not be fitted within the limits.
    pub unresolved: Vec<ActivityId>,
    pub finish_before: Option<NaiveDate>,
    pub finish_after: Option<NaiveDate>,
}

/// The first `dur` working days from `start`.
fn work_days(cal: &Calendar, start: NaiveDate, dur: i64) -> Vec<NaiveDate> {
    let dur = dur.clamp(0, v6_core::MAX_WORK_DAYS);
    let mut days = Vec::with_capacity(dur.min(4096) as usize);
    let mut d = start;
    let mut guard = 0;
    while (days.len() as i64) < dur && guard < 366 * 50 {
        if cal.is_work_day(d) {
            days.push(d);
        }
        d = next(d);
        guard += 1;
    }
    days
}

/// The calendar each activity works on (see `Schedule::scheduling_calendars`).
fn calendars(s: &Schedule) -> HashMap<ActivityId, &Calendar> {
    s.activities
        .iter()
        .map(|a| a.id)
        .zip(s.scheduling_calendars())
        .collect()
}

/// Daily usage of every resource for a calculated schedule.
pub fn usage(s: &Schedule, r: &ScheduleResult) -> Usage {
    let mut out: Usage = HashMap::new();
    let by_id: HashMap<ActivityId, &Activity> = s.activities.iter().map(|a| (a.id, a)).collect();
    let cals = calendars(s);
    for asg in &s.assignments {
        let (Some(&a), Some(res)) = (by_id.get(&asg.activity), r.activities.get(&asg.activity))
        else {
            continue;
        };
        if a.kind.is_milestone() || asg.units_per_day <= 0.0 {
            continue;
        }
        let cal = cals[&a.id];
        let mut d = res.early_start;
        while d < res.early_finish {
            if cal.is_work_day(d) {
                *out.entry(asg.resource).or_default().entry(d).or_default() += asg.units_per_day;
            }
            d = next(d);
        }
    }
    out
}

/// Days on which a levelled resource is used beyond its limit.
pub fn overloads(s: &Schedule, usage: &Usage) -> Vec<Overload> {
    let mut out = Vec::new();
    for res in s.resources.iter().filter(|r| r.is_levelled()) {
        let limit = res.max_units_per_day.unwrap_or(f64::INFINITY);
        for (&date, &demand) in usage.get(&res.id).into_iter().flatten() {
            if demand > limit + EPS {
                out.push(Overload {
                    resource: res.id,
                    date,
                    demand,
                    limit,
                });
            }
        }
    }
    out.sort_by_key(|o| (o.date, o.resource));
    out
}

/// Schedule `s` with resource leveling.
pub fn level(s: &Schedule, opts: &LevelOptions) -> Result<(ScheduleResult, LevelReport), CpmError> {
    let base = schedule(s)?;
    let cals = calendars(s);

    let day = |d: NaiveDate| i64::from(d.num_days_from_ce());
    let priority: HashMap<ActivityId, Priority> = s
        .activities
        .iter()
        .filter_map(|a| {
            let r = base.activities.get(&a.id)?;
            let tf = r.total_float.unwrap_or(i64::MIN);
            let value = |k: LevelKey| match k {
                LevelKey::EarlyStart => day(r.early_start),
                LevelKey::EarlyFinish => day(r.early_finish),
                LevelKey::LateStart => day(r.late_start),
                LevelKey::LateFinish => day(r.late_finish),
                LevelKey::TotalFloat => tf,
                LevelKey::ActivityId => 0,
            };
            let mut keys: Vec<i64> = opts
                .priority
                .iter()
                .filter(|(k, _)| *k != LevelKey::ActivityId)
                .map(|&(k, desc)| if desc { -value(k) } else { value(k) })
                .collect();
            keys.extend([day(r.late_start), tf, day(r.early_start)]);
            Some((a.id, (keys, a.code.clone())))
        })
        .collect();

    // Demand per activity index on levelled resources: (resource, units/day, limit).
    let index: HashMap<ActivityId, usize> = s
        .activities
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();
    let mut demand: HashMap<usize, Vec<(ResourceId, f64, f64)>> = HashMap::new();
    for asg in s.assignments.iter().filter(|a| a.units_per_day > 0.0) {
        let (Some(&i), Some(res)) = (index.get(&asg.activity), s.resource(asg.resource)) else {
            continue;
        };
        let chosen = opts.resources.as_ref().is_none_or(|l| l.contains(&res.id));
        if let (true, true, Some(limit)) = (chosen, res.is_levelled(), res.max_units_per_day) {
            demand
                .entry(i)
                .or_default()
                .push((res.id, asg.units_per_day, limit));
        }
    }

    let mut used: Usage = HashMap::new();
    let mut unresolved = Vec::new();
    let leveled = {
        let mut place =
            |i: usize, a: &Activity, cal: &Calendar, start: NaiveDate, dur: i64| -> NaiveDate {
                let Some(dem) = demand.get(&i) else {
                    return start;
                };
                if dur <= 0 || a.kind.is_milestone() {
                    return start;
                }
                let fits_with = |used: &Usage, t: NaiveDate, factor: f64| {
                    work_days(cal, t, dur).iter().all(|d| {
                        dem.iter().all(|&(r, u, lim)| {
                            used.get(&r).and_then(|m| m.get(d)).copied().unwrap_or(0.0) + u
                                <= lim * factor + EPS
                        })
                    })
                };
                let fits = |used: &Usage, t: NaiveDate| fits_with(used, t, 1.0);
                let fixed = a.status != Status::NotStarted
                    || a.constraints.iter().any(|c| {
                        matches!(
                            c.kind,
                            ConstraintKind::MandatoryStart | ConstraintKind::MandatoryFinish
                        )
                    });
                let impossible = dem.iter().any(|&(_, u, lim)| u > lim + EPS);

                let mut t = start;
                if fixed || impossible {
                    if !fits(&used, t) {
                        unresolved.push(a.id);
                    }
                } else {
                    let latest = if opts.within_float {
                        base.activities.get(&a.id).map(|r| {
                            cal.add_work_days(r.late_start, -opts.preserve_min_float.max(0))
                        })
                    } else {
                        None
                    };
                    // Earliest slot from `start` that fits with `factor`
                    // times the limits, no later than `latest`.
                    let search = |used: &Usage, factor: f64| {
                        let mut t = start;
                        for _ in 0..=MAX_SHIFT_DAYS {
                            // The float limit caps the delay; staying put is
                            // always allowed.
                            if t > start && latest.is_some_and(|l| t > l) {
                                return None;
                            }
                            if fits_with(used, t, factor) {
                                return Some(t);
                            }
                            t = cal.snap_start(next(t));
                        }
                        None
                    };
                    let extra = 1.0 + opts.max_overallocation_pct.max(0.0) / 100.0;
                    t = match search(&used, 1.0) {
                        Some(t) => t,
                        None => match (latest.is_some() && extra > 1.0)
                            .then(|| search(&used, extra))
                            .flatten()
                        {
                            Some(t) => t,
                            None => {
                                unresolved.push(a.id);
                                start
                            }
                        },
                    };
                }
                for d in work_days(cal, t, dur) {
                    for &(r, u, _) in dem {
                        *used.entry(r).or_default().entry(d).or_default() += u;
                    }
                }
                t
            };
        run(s, Some(&priority), &mut place)?
    };

    // Like P6, keep the leveled sequence in the late dates: an activity that
    // leveling delayed waits for the work on the same resource that freed it
    // up, so the backward pass treats those as finish-to-start links.
    // Finish dates of the levelled work on each resource, to find the
    // activity that freed a resource without scanning every activity.
    let mut finishes: HashMap<ResourceId, BTreeMap<NaiveDate, Vec<usize>>> = HashMap::new();
    for (i, a) in s.activities.iter().enumerate() {
        let (Some(da), Some(la)) = (demand.get(&i), leveled.activities.get(&a.id)) else {
            continue;
        };
        for &(r, ..) in da {
            finishes
                .entry(r)
                .or_default()
                .entry(la.early_finish)
                .or_default()
                .push(i);
        }
    }
    let mut links = Vec::new();
    for (j, b) in s.activities.iter().enumerate() {
        let (Some(db), Some(bb), Some(lb)) = (
            demand.get(&j),
            base.activities.get(&b.id),
            leveled.activities.get(&b.id),
        ) else {
            continue;
        };
        if b.status != Status::NotStarted || lb.early_start <= bb.early_start {
            continue;
        }
        let cal = cals[&b.id];
        // Finishes that snap forward to b's start lie in [snap_finish(start), start].
        let window = cal.snap_finish(lb.early_start)..=lb.early_start;
        let mut freed: BTreeSet<usize> = BTreeSet::new();
        for &(r, ..) in db {
            for (_, ids) in finishes
                .get(&r)
                .into_iter()
                .flat_map(|m| m.range(window.clone()))
            {
                freed.extend(ids.iter().copied().filter(|&i| i != j));
            }
        }
        for i in freed {
            let a = &s.activities[i];
            let la = &leveled.activities[&a.id];
            if cal.snap_start(la.early_finish) == lb.early_start {
                links.push(Relationship {
                    predecessor: a.id,
                    successor: b.id,
                    kind: RelType::FinishToStart,
                    lag_days: 0,
                });
            }
        }
    }
    let leveled = if links.is_empty() {
        leveled
    } else {
        let mut s2 = s.clone();
        s2.relationships.extend(links);
        let mut hold = |_: usize, a: &Activity, _: &Calendar, start: NaiveDate, _: i64| {
            leveled
                .activities
                .get(&a.id)
                .map_or(start, |l| start.max(l.early_start))
        };
        let mut r = run(&s2, Some(&priority), &mut hold)?;
        r.relationship_gaps.truncate(s.relationships.len());
        r
    };

    let mut delayed = Vec::new();
    for a in s
        .activities
        .iter()
        .filter(|a| a.status == Status::NotStarted)
    {
        let (Some(b), Some(l)) = (base.activities.get(&a.id), leveled.activities.get(&a.id)) else {
            continue;
        };
        if l.early_start > b.early_start {
            delayed.push((
                a.id,
                cals[&a.id].work_days_between(b.early_start, l.early_start),
            ));
        }
    }
    unresolved.sort_unstable();
    unresolved.dedup();
    let report = LevelReport {
        delayed,
        unresolved,
        finish_before: Some(base.project_finish_date),
        finish_after: Some(leveled.project_finish_date),
    };
    Ok((leveled, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use v6_core::{Activity, Assignment, Project, RelType, Relationship, Resource, ResourceKind};

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn base(max: Option<f64>, kind: ResourceKind) -> Schedule {
        let mut s = Schedule::new(Project {
            id: 1,
            code: "T".into(),
            name: "T".into(),
            data_date: d("2026-01-05"),
            default_calendar: None,
            must_finish_by: None,
        });
        s.resources.push(Resource {
            id: 7,
            code: "CRW".into(),
            name: "Crew".into(),
            kind,
            max_units_per_day: max,
            calendar: None,
        });
        s
    }

    fn assign(s: &mut Schedule, act: u64, units: f64) {
        s.assignments.push(Assignment {
            activity: act,
            resource: 7,
            units_per_day: units,
        });
    }

    #[test]
    fn usage_counts_working_days() {
        let mut s = base(Some(4.0), ResourceKind::Labor);
        s.activities.push(Activity::new(1, "A", "A", 3));
        assign(&mut s, 1, 2.0);
        let r = schedule(&s).unwrap();
        let u = usage(&s, &r);
        assert_eq!(u[&7].len(), 3);
        assert!(u[&7].values().all(|&v| v == 2.0));
    }

    #[test]
    fn parallel_overload_is_serialised() {
        let mut s = base(Some(4.0), ResourceKind::Labor);
        s.activities
            .extend([Activity::new(1, "A", "A", 5), Activity::new(2, "B", "B", 5)]);
        assign(&mut s, 1, 3.0);
        assign(&mut s, 2, 3.0);
        let r = schedule(&s).unwrap();
        assert_eq!(overloads(&s, &usage(&s, &r)).len(), 5);

        let (l, rep) = level(&s, &LevelOptions::default()).unwrap();
        assert_eq!(l.activities[&1].start, d("2026-01-05"));
        assert_eq!(l.activities[&2].start, d("2026-01-12"));
        assert_eq!(rep.delayed, vec![(2, 5)]);
        assert!(rep.unresolved.is_empty());
        assert!(overloads(&s, &usage(&s, &l)).is_empty());
        assert_eq!(rep.finish_after, Some(d("2026-01-16")));
    }

    #[test]
    fn critical_work_goes_first_and_successors_follow() {
        let mut s = base(Some(3.0), ResourceKind::Labor);
        // B has float, A is critical: B waits for A, and C (after B) moves too.
        s.activities.extend([
            Activity::new(1, "A", "Critical", 6),
            Activity::new(2, "B", "Floaty", 2),
            Activity::new(3, "C", "After B", 1),
        ]);
        s.relationships.push(Relationship {
            predecessor: 2,
            successor: 3,
            kind: RelType::FinishToStart,
            lag_days: 0,
        });
        assign(&mut s, 1, 2.0);
        assign(&mut s, 2, 2.0);
        let (l, _) = level(&s, &LevelOptions::default()).unwrap();
        assert_eq!(l.activities[&1].start, d("2026-01-05"));
        assert_eq!(l.activities[&2].start, d("2026-01-13"));
        assert_eq!(l.activities[&3].start, d("2026-01-15"));
    }

    #[test]
    fn within_float_leaves_unfixable_overload() {
        let mut s = base(Some(3.0), ResourceKind::Labor);
        s.activities.extend([
            Activity::new(1, "A", "Long", 10),
            Activity::new(2, "B", "Short", 3),
        ]);
        assign(&mut s, 1, 2.0);
        assign(&mut s, 2, 2.0);
        // B has 7 days float but would need 10 days of delay.
        let within = LevelOptions {
            within_float: true,
            ..Default::default()
        };
        let (l, rep) = level(&s, &within).unwrap();
        assert_eq!(l.activities[&2].start, d("2026-01-05"));
        assert_eq!(rep.unresolved, vec![2]);
        // Without the limit B is pushed past A.
        let (l, rep) = level(&s, &LevelOptions::default()).unwrap();
        assert_eq!(l.activities[&2].start, d("2026-01-19"));
        assert!(rep.unresolved.is_empty());
    }

    #[test]
    fn preserve_float_and_overallocation_allowance() {
        let mut s = base(Some(3.0), ResourceKind::Labor);
        s.activities.extend([
            Activity::new(1, "A", "Long", 6),
            Activity::new(2, "B", "Short", 3),
            Activity::new(3, "C", "Tail", 4),
        ]);
        s.relationships.push(Relationship {
            predecessor: 1,
            successor: 3,
            kind: RelType::FinishToStart,
            lag_days: 0,
        });
        assign(&mut s, 1, 2.0);
        assign(&mut s, 2, 2.0);
        // B has 7 days of float and needs 6 days of delay: it fits…
        let mut o = LevelOptions {
            within_float: true,
            ..Default::default()
        };
        let (l, _) = level(&s, &o).unwrap();
        assert_eq!(l.activities[&2].start, d("2026-01-13"));
        // …unless 2 days of float must be kept.
        o.preserve_min_float = 2;
        let (l, rep) = level(&s, &o).unwrap();
        assert_eq!(l.activities[&2].start, d("2026-01-05"));
        assert_eq!(rep.unresolved, vec![2]);
        // Allowing 50% over the limit (4.5) lets it stay put without a report.
        o.max_overallocation_pct = 50.0;
        let (l, rep) = level(&s, &o).unwrap();
        assert_eq!(l.activities[&2].start, d("2026-01-05"));
        assert!(rep.unresolved.is_empty());
    }

    #[test]
    fn materials_and_unlimited_resources_are_not_levelled() {
        for (max, kind) in [
            (Some(1.0), ResourceKind::Material),
            (None, ResourceKind::Labor),
        ] {
            let mut s = base(max, kind);
            s.activities
                .extend([Activity::new(1, "A", "A", 2), Activity::new(2, "B", "B", 2)]);
            assign(&mut s, 1, 5.0);
            assign(&mut s, 2, 5.0);
            let (l, rep) = level(&s, &LevelOptions::default()).unwrap();
            assert_eq!(l.activities[&2].start, d("2026-01-05"));
            assert!(rep.delayed.is_empty());
        }
    }

    #[test]
    fn started_work_keeps_its_place_and_uses_capacity() {
        let mut s = base(Some(2.0), ResourceKind::Labor);
        let mut a = Activity::new(1, "A", "Underway", 5);
        a.status = Status::InProgress;
        a.actual_start = Some(d("2025-12-29"));
        a.remaining_days = 3;
        s.activities.extend([a, Activity::new(2, "B", "New", 2)]);
        assign(&mut s, 1, 2.0);
        assign(&mut s, 2, 1.0);
        let (l, rep) = level(&s, &LevelOptions::default()).unwrap();
        assert_eq!(l.activities[&1].finish, d("2026-01-07"));
        assert_eq!(l.activities[&2].start, d("2026-01-08"));
        assert_eq!(rep.delayed, vec![(2, 3)]);
    }

    #[test]
    fn requirement_above_limit_is_reported_not_looped() {
        let mut s = base(Some(2.0), ResourceKind::Labor);
        s.activities.push(Activity::new(1, "A", "Too big", 2));
        assign(&mut s, 1, 5.0);
        let (l, rep) = level(&s, &LevelOptions::default()).unwrap();
        assert_eq!(l.activities[&1].start, d("2026-01-05"));
        assert_eq!(rep.unresolved, vec![1]);
    }

    #[test]
    fn priorities_resource_choice_and_leveled_late_dates() {
        use v6_core::{Constraint, LevelKey};
        let mut s = base(Some(1.0), ResourceKind::Labor);
        s.resources.push(Resource {
            id: 8,
            code: "OTH".into(),
            name: "Other".into(),
            kind: ResourceKind::Labor,
            max_units_per_day: Some(1.0),
            calendar: None,
        });
        // A has float; B is held to Wednesday and drives the finish.
        let mut b = Activity::new(2, "B", "Held", 5);
        b.constraints.push(Constraint {
            kind: ConstraintKind::StartOnOrAfter,
            date: Some(d("2026-01-07")),
        });
        s.activities.extend([
            Activity::new(1, "A", "Floaty", 3),
            b,
            Activity::new(3, "C", "Other 1", 2),
            Activity::new(4, "D", "Other 2", 2),
        ]);
        assign(&mut s, 1, 1.0);
        assign(&mut s, 2, 1.0);
        for act in [3, 4] {
            s.assignments.push(Assignment {
                activity: act,
                resource: 8,
                units_per_day: 1.0,
            });
        }

        // Default priorities: B (earlier late start) goes first, A waits.
        let (l, _) = level(&s, &LevelOptions::default()).unwrap();
        assert_eq!(l.activities[&2].start, d("2026-01-07"));
        assert_eq!(l.activities[&1].start, d("2026-01-14"));
        assert_ne!(l.activities[&3].start, l.activities[&4].start);

        // P6 style: early start first, and only the crew is leveled.
        let opts = LevelOptions {
            priority: vec![(LevelKey::EarlyStart, false)],
            resources: Some(vec![7]),
            ..Default::default()
        };
        let (l, rep) = level(&s, &opts).unwrap();
        assert_eq!(l.activities[&1].start, d("2026-01-05"));
        assert_eq!(l.activities[&2].start, d("2026-01-08"));
        assert_eq!(rep.delayed, vec![(2, 1)]);
        // The other resource is not leveled.
        assert_eq!(l.activities[&3].start, l.activities[&4].start);
        // B waits for A on the crew, so A has no float left (as P6 reports).
        assert_eq!(l.activities[&1].total_float, Some(0));
        assert!(l.activities[&1].critical);
        assert_eq!(l.relationship_gaps.len(), s.relationships.len());
    }
}
