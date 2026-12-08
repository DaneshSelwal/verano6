//! Scheduling in parts of a day.
//!
//! Schedules are copied onto a timeline of half-hour slots and scheduled by
//! the CPM passes there, as P6 schedules in hours: every calendar switches
//! to slot mode (see [`v6_core::calendar::Slots`]), durations and lags
//! become slots (exact hours where P6 gave part days), and dates become
//! slot positions. The results are mapped back to dates and working days.
//!
//! Working in time rather than whole days matters at day boundaries: a
//! start milestone can sit at the end of a day, a finish milestone at its
//! start, and negative lags don't lose a day to rounding.

use crate::{ActivityResult, ScheduleResult, Warning};
use chrono::{Datelike, NaiveDate};
use std::collections::HashMap;
use v6_core::calendar::{Slots, next};
use v6_core::{ActivityId, Calendar, CriticalBy, LagCalendar, Schedule};

/// Half-hour slots.
const PER_DAY: i64 = 48;

pub(crate) struct Ctx {
    /// Working slots per day of each activity's calendar.
    width: HashMap<ActivityId, i64>,
    epoch: NaiveDate,
}

fn epoch() -> NaiveDate {
    NaiveDate::from_ymd_opt(1900, 1, 1).expect("valid date")
}

/// Working slots per day for a calendar.
fn width_of(c: &Calendar) -> i64 {
    ((c.hours_per_day * 2.0).round() as i64).clamp(1, PER_DAY)
}

fn slots_for(c: &Calendar) -> Slots {
    // P6's own hours when every working day shares them.
    if let Some((start, hours)) = c.work_times.as_ref().and_then(|t| t.uniform()) {
        let per = PER_DAY as f64 / 24.0;
        let from = ((start * per).round() as i64).clamp(0, PER_DAY - 1);
        let to = (from + (hours * per).round() as i64).clamp(from + 1, PER_DAY);
        return Slots {
            epoch: epoch(),
            per_day: PER_DAY,
            from,
            to,
        };
    }
    let w = width_of(c);
    // Working time from 08:00 when the day is short enough, as in P6's
    // standard calendars; otherwise ending at midnight.
    let from = if w <= 32 { 16 } else { PER_DAY - w };
    Slots {
        epoch: epoch(),
        per_day: PER_DAY,
        from,
        to: from + w,
    }
}

/// Can the schedule go on the slot timeline? Its dates must fit it (from
/// 1900 to about 7000, far beyond any real project); otherwise it is
/// scheduled in whole days.
pub(crate) fn fits(s: &Schedule) -> bool {
    let ok = |d: &NaiveDate| (1900..=5000).contains(&d.year());
    ok(&s.project.data_date)
        && s.project.must_finish_by.iter().all(ok)
        && s.activities.iter().all(|a| {
            [
                a.actual_start,
                a.actual_finish,
                a.expected_finish,
                a.suspend,
                a.resume,
            ]
            .iter()
            .flatten()
            .all(ok)
                && a.constraints.iter().filter_map(|c| c.date.as_ref()).all(ok)
        })
        && s.external
            .values()
            .flat_map(|e| [e.early_start, e.late_finish])
            .flatten()
            .all(|d| ok(&d))
}

/// Copy `s` onto the slot timeline.
pub(crate) fn to_slots(s: &Schedule) -> (Schedule, Ctx) {
    let e = epoch();
    let sl = Slots {
        epoch: e,
        per_day: PER_DAY,
        from: 0,
        to: PER_DAY,
    };
    let at = |d: NaiveDate| if d < e { d } else { sl.join(d, 0) };
    let at_end = |d: NaiveDate| if d < e { d } else { sl.join(d, PER_DAY - 1) };

    let mut v = s.clone();
    if v.calendars.is_empty() {
        v.calendars.push(Calendar::standard(0));
        v.project.default_calendar = Some(0);
    }
    for c in &mut v.calendars {
        c.slots = Some(slots_for(c));
        // Uniform hours are fully described by `slots`; the per-day path
        // is only for calendars whose days differ.
        if c.work_times.as_ref().is_some_and(|t| t.uniform().is_some()) {
            c.work_times = None;
        }
    }
    v.project.data_date = at(s.project.data_date);
    v.project.must_finish_by = s.project.must_finish_by.map(at_end);

    let width_for = |a: &v6_core::Activity| width_of(s.calendar_for(a));
    let mut width = HashMap::with_capacity(s.activities.len());
    // Durations are hours on the activity's own calendar (as P6 stores
    // them), worked on the calendar it is scheduled on.
    // Each activity's scheduling calendar, by position in `v.calendars`.
    let sched: Vec<usize> = v
        .scheduling_calendars()
        .into_iter()
        .map(|c| {
            v.calendars
                .iter()
                .position(|k| std::ptr::eq(k, c))
                .unwrap_or(0)
        })
        .collect();
    let cals = &v.calendars;
    for ((a, src), &ci) in v.activities.iter_mut().zip(&s.activities).zip(&sched) {
        let cal = &cals[ci];
        let w = width_for(src);
        width.insert(a.id, w);
        // A start date means the start of work that day.
        let at_work = |d: NaiveDate| {
            if d < e {
                d
            } else {
                let (from, to) = cal.work_span(d);
                sl.join(d, if to > from { from } else { 0 })
            }
        };
        let (orig, rem) = match s.exact_duration_hours(src) {
            Some((o, r)) => ((o * 2.0).round() as i64, (r * 2.0).round() as i64),
            None => {
                let days = |d: i64| d.clamp(0, v6_core::MAX_WORK_DAYS) * w;
                (days(src.duration_days), days(src.remaining_days))
            }
        };
        a.duration_days = orig.max(0);
        a.remaining_days = rem.max(0);
        a.actual_start = src.actual_start.map(at);
        a.actual_finish = src.actual_finish.map(at_end);
        a.expected_finish = src.expected_finish.map(at_end);
        a.suspend = src.suspend.map(at);
        a.resume = src.resume.map(at);
        for c in &mut a.constraints {
            c.date = c.date.map(|d| {
                if c.kind.is_finish() {
                    at_end(d)
                } else {
                    at_work(d)
                }
            });
        }
        if let Some(x) = v.external.get_mut(&src.id) {
            x.early_start = x.early_start.map(at_work);
            x.late_finish = x.late_finish.map(at_end);
        }
    }
    let project_w = width_of(s.default_calendar());
    for (r, src) in v.relationships.iter_mut().zip(&s.relationships) {
        r.lag_days = match s.exact_lag_hours(src) {
            Some(h) => (h * 2.0).round() as i64,
            None => {
                let w = match s.options.lag_calendar {
                    LagCalendar::Successor => width.get(&src.successor),
                    LagCalendar::Predecessor => width.get(&src.predecessor),
                    LagCalendar::TwentyFourHour => Some(&PER_DAY),
                    LagCalendar::ProjectDefault => Some(&project_w),
                }
                .copied()
                .unwrap_or(project_w);
                src.lag_days * w
            }
        };
    }
    (v, Ctx { width, epoch: e })
}

/// Map results on the slot timeline back to dates and working days.
pub(crate) fn from_slots(s: &Schedule, r: ScheduleResult, ctx: &Ctx) -> ScheduleResult {
    let sl = Slots {
        epoch: ctx.epoch,
        per_day: PER_DAY,
        from: 0,
        to: PER_DAY,
    };
    let floor = |t: NaiveDate| if t < ctx.epoch { t } else { sl.split(t).0 };
    // An exclusive finish part-way through a day covers that day.
    let ceil = |t: NaiveDate| {
        if t < ctx.epoch {
            return t;
        }
        let (d, k) = sl.split(t);
        if k == 0 { d } else { next(d) }
    };
    let w_of = |id: ActivityId| ctx.width.get(&id).copied().unwrap_or(16);
    let days = |slots: i64, w: i64| slots as f64 / w as f64;
    let whole = |slots: i64, w: i64| -> i64 {
        // Round toward the side that keeps its meaning: any positive gap
        // is at least a day, any shortfall at least a day late.
        if slots > 0 {
            (slots + w - 1) / w
        } else {
            -((-slots + w - 1) / w)
        }
    };
    let limit = match s.options.critical {
        CriticalBy::TotalFloat(l) => Some(l),
        CriticalBy::LongestPath => None,
    };
    let activities = r
        .activities
        .into_iter()
        .map(|(id, a)| {
            let w = w_of(id);
            let exact = a.total_float.map(|f| days(f, w));
            let critical = match (limit, exact) {
                (Some(l), Some(f)) => f <= l + 1e-9,
                (Some(_), None) => false,
                (None, _) => a.critical,
            };
            (
                id,
                ActivityResult {
                    early_start: floor(a.early_start),
                    early_finish: ceil(a.early_finish),
                    late_start: floor(a.late_start),
                    late_finish: ceil(a.late_finish),
                    start: floor(a.start),
                    finish: floor(a.finish),
                    late_start_date: floor(a.late_start_date),
                    late_finish_date: floor(a.late_finish_date),
                    total_float: exact.map(|f| f.round() as i64),
                    free_float: a.free_float.map(|f| days(f, w).round() as i64),
                    total_float_exact: exact,
                    critical,
                },
            )
        })
        .collect();
    let relationship_gaps = r
        .relationship_gaps
        .iter()
        .zip(&s.relationships)
        .map(|(g, rel)| g.map(|g| whole(g, w_of(rel.successor))))
        .collect();
    let warnings = r
        .warnings
        .into_iter()
        .map(|w| match w {
            Warning::NegativeFloat(id, f) => Warning::NegativeFloat(id, whole(f, w_of(id))),
            other => other,
        })
        .collect();
    ScheduleResult {
        activities,
        relationship_gaps,
        project_finish: ceil(r.project_finish),
        project_finish_date: floor(r.project_finish_date),
        warnings,
    }
}
