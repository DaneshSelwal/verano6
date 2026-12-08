use chrono::{Datelike, Days, NaiveDate, Weekday};
use std::collections::BTreeMap;

use crate::CalendarId;

/// A working-day calendar: a weekly pattern plus dated exceptions.
#[derive(Debug, Clone, PartialEq)]
pub struct Calendar {
    pub id: CalendarId,
    pub name: String,
    /// Working days, indexed Monday = 0 … Sunday = 6.
    pub work_week: [bool; 7],
    pub hours_per_day: f64,
    /// Dated exceptions: `false` = holiday, `true` = extra working day.
    pub exceptions: BTreeMap<NaiveDate, bool>,
    /// Slot mode, for scheduling in parts of a day: dates passed to this
    /// calendar are then slots on a timeline (see [`Slots`]), not days.
    pub slots: Option<Slots>,
    /// The hours of work on each day, from P6's calendar data. In slot mode
    /// each day then works its own hours; otherwise every working day works
    /// `slots.from..slots.to`.
    pub work_times: Option<WorkTimes>,
}

/// When work happens on each day: a start hour and a number of hours.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WorkTimes {
    /// Start (hour of the day) and hours of work for each weekday,
    /// Monday = 0. Non-working weekdays have 0 hours.
    pub week: [(f64, f64); 7],
    /// Working exceptions with their own hours (holidays stay in
    /// `Calendar::exceptions` only).
    pub days: BTreeMap<NaiveDate, (f64, f64)>,
}

impl WorkTimes {
    /// The one start and length every working day shares, if they all do.
    pub fn uniform(&self) -> Option<(f64, f64)> {
        let mut it = self
            .week
            .iter()
            .chain(self.days.values())
            .filter(|w| w.1 > 0.0);
        let first = *it.next()?;
        it.all(|w| (w.0 - first.0).abs() < 1e-9 && (w.1 - first.1).abs() < 1e-9)
            .then_some(first)
    }
}

/// A timeline of equal slots (for example half hours): slot `k` of day `d`
/// is the date `epoch + (d - epoch) * per_day + k`. Each working day works
/// slots `from..to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slots {
    pub epoch: NaiveDate,
    pub per_day: i64,
    pub from: i64,
    pub to: i64,
}

impl Slots {
    /// The day and slot of a timeline date.
    pub fn split(&self, t: NaiveDate) -> (NaiveDate, i64) {
        let idx = (t - self.epoch).num_days();
        (
            shift(self.epoch, idx.div_euclid(self.per_day)),
            idx.rem_euclid(self.per_day),
        )
    }

    /// The timeline date of slot `k` of `day`.
    pub fn join(&self, day: NaiveDate, k: i64) -> NaiveDate {
        shift(self.epoch, (day - self.epoch).num_days() * self.per_day + k)
    }
}

/// Slots `from..to` for work starting at hour `start` and lasting `hours`.
fn to_span(sl: Slots, (start, hours): (f64, f64)) -> (i64, i64) {
    let per = sl.per_day as f64 / 24.0;
    let from = ((start * per).round() as i64).clamp(0, sl.per_day);
    (
        from,
        (from + (hours * per).round() as i64).clamp(from, sl.per_day),
    )
}

/// Guard against calendars with no working days at all.
const MAX_SCAN_DAYS: u32 = 366 * 50;

impl Calendar {
    /// Monday–Friday, 8 hours per day, no holidays.
    pub fn standard(id: CalendarId) -> Self {
        Self {
            id,
            name: "Standard 5-day".into(),
            work_week: [true, true, true, true, true, false, false],
            hours_per_day: 8.0,
            exceptions: BTreeMap::new(),
            slots: None,
            work_times: None,
        }
    }

    /// Drop `work_times` when they say no more than the defaults: every
    /// working day works `hours_per_day` from 08:00 (or ending at midnight
    /// for days over 16 hours).
    pub fn simplify_work_times(&mut self) {
        let default_start = if self.hours_per_day <= 16.0 {
            8.0
        } else {
            24.0 - self.hours_per_day
        };
        if let Some(wt) = &self.work_times
            && let Some((start, hours)) = wt.uniform()
            && (start - default_start).abs() < 1e-9
            && (hours - self.hours_per_day).abs() < 1e-9
        {
            self.work_times = None;
        }
    }

    /// In slot mode, the working slots `from..to` of `day` (`from == to`
    /// when it has none).
    pub fn work_span(&self, day: NaiveDate) -> (i64, i64) {
        let Some(sl) = self.slots else {
            return (0, 0);
        };
        if !self.day_is_work(day) {
            return (0, 0);
        }
        let Some(wt) = &self.work_times else {
            return (sl.from, sl.to);
        };
        match wt.days.get(&day) {
            Some(&w) => to_span(sl, w),
            None => self.weekday_span(sl, wt, day.weekday().num_days_from_monday() as usize),
        }
    }

    /// The working slots of a weekday that works (from `WorkTimes::week`).
    fn weekday_span(&self, sl: Slots, wt: &WorkTimes, wd: usize) -> (i64, i64) {
        let w = wt.week[wd];
        // A working day without hours of its own: 08:00 for a normal day.
        to_span(
            sl,
            if w.1 > 0.0 {
                w
            } else {
                (8.0, self.hours_per_day)
            },
        )
    }

    /// Working slots in the whole days `[a, b)` (slot mode).
    fn slots_in_days(&self, a: NaiveDate, b: NaiveDate) -> i64 {
        if b <= a {
            return 0;
        }
        let (Some(sl), Some(wt)) = (self.slots, &self.work_times) else {
            let w = self.slots.map_or(1, |sl| sl.to - sl.from);
            return self.day_between(a, b).max(0) * w;
        };
        let width = |d: NaiveDate| {
            let (f, t) = self.work_span(d);
            t - f
        };
        // Whole weeks from the weekly pattern, then the days that differ.
        let week: [i64; 7] = std::array::from_fn(|wd| {
            if self.work_week[wd] {
                let (f, t) = self.weekday_span(sl, wt, wd);
                t - f
            } else {
                0
            }
        });
        let per_week: i64 = week.iter().sum();
        let days = (b - a).num_days();
        let first = a.weekday().num_days_from_monday() as i64;
        let mut count = days / 7 * per_week;
        for k in 0..days % 7 {
            count += week[((first + k) % 7) as usize];
        }
        let differs = self.exceptions.range(a..b).map(|(d, _)| *d).chain(
            wt.days
                .range(a..b)
                .map(|(d, _)| *d)
                .filter(|d| !self.exceptions.contains_key(d)),
        );
        for d in differs {
            count += width(d) - week[d.weekday().num_days_from_monday() as usize];
        }
        count
    }

    /// The day on which `n > 0` working slots counted from the start of
    /// `start` run out, and the slots before that day.
    fn slot_day_forward(&self, start: NaiveDate, n: i64) -> (NaiveDate, i64) {
        let sl = self.slots.expect("slot mode");
        if self.work_times.is_none() {
            let w = (sl.to - sl.from).max(1);
            let days = (n + w - 1) / w;
            return (prev(self.day_add(start, days)), (days - 1) * w);
        }
        let mut hi = 8i64;
        while self.slots_in_days(start, shift(start, hi)) < n {
            if hi > 8 * crate::MAX_WORK_DAYS {
                return (shift(start, hi), n);
            }
            hi *= 2;
        }
        let mut lo = 1i64;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.slots_in_days(start, shift(start, mid)) >= n {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let last = shift(start, lo - 1);
        (last, self.slots_in_days(start, last))
    }

    /// The day on which `n > 0` working slots counted back from the start
    /// of `end` run out, and the slots after that day (before `end`).
    fn slot_day_backward(&self, end: NaiveDate, n: i64) -> (NaiveDate, i64) {
        let sl = self.slots.expect("slot mode");
        if self.work_times.is_none() {
            let w = (sl.to - sl.from).max(1);
            let days = (n + w - 1) / w;
            return (self.day_add(end, -days), (days - 1) * w);
        }
        let mut hi = 8i64;
        while self.slots_in_days(shift(end, -hi), end) < n {
            if hi > 8 * crate::MAX_WORK_DAYS {
                return (shift(end, -hi), n);
            }
            hi *= 2;
        }
        let mut lo = 1i64;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.slots_in_days(shift(end, -mid), end) >= n {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let first = shift(end, -lo);
        (first, self.slots_in_days(next(first), end))
    }

    pub fn is_work_day(&self, d: NaiveDate) -> bool {
        match self.slots {
            Some(sl) => {
                let (day, k) = sl.split(d);
                let (f, t) = self.work_span(day);
                k >= f && k < t
            }
            None => self.day_is_work(d),
        }
    }

    fn has_any_work(&self) -> bool {
        if !self.day_has_work() {
            return false;
        }
        match (self.slots, &self.work_times) {
            (None, _) => true,
            (Some(sl), None) => sl.to > sl.from,
            (Some(sl), Some(wt)) => {
                (0..7).any(|wd| {
                    self.work_week[wd] && {
                        let (f, t) = self.weekday_span(sl, wt, wd);
                        t > f
                    }
                }) || wt.days.values().any(|&w| {
                    let (f, t) = to_span(sl, w);
                    t > f
                })
            }
        }
    }

    /// The next working day after `day` (slot mode), if any within reach.
    fn next_work_day(&self, day: NaiveDate) -> NaiveDate {
        let mut d = self.day_snap_start(next(day));
        for _ in 0..MAX_SCAN_DAYS {
            let (f, t) = self.work_span(d);
            if t > f {
                break;
            }
            d = self.day_snap_start(next(d));
        }
        d
    }

    /// The last working day before `day` (slot mode).
    fn prev_work_day(&self, day: NaiveDate) -> NaiveDate {
        let mut d = prev(self.day_snap_finish(day));
        for _ in 0..MAX_SCAN_DAYS {
            let (f, t) = self.work_span(d);
            if t > f {
                break;
            }
            d = prev(self.day_snap_finish(d));
        }
        d
    }

    /// First working time at or after `t`.
    pub fn snap_start(&self, t: NaiveDate) -> NaiveDate {
        let Some(sl) = self.slots else {
            return self.day_snap_start(t);
        };
        if !self.has_any_work() {
            return t;
        }
        let (day, k) = sl.split(t);
        let (f, e) = self.work_span(day);
        if k < e && f < e {
            return sl.join(day, k.max(f));
        }
        let d = self.next_work_day(day);
        sl.join(d, self.work_span(d).0)
    }

    /// Latest exclusive finish at or before `t` (just after working time).
    pub fn snap_finish(&self, t: NaiveDate) -> NaiveDate {
        let Some(sl) = self.slots else {
            return self.day_snap_finish(t);
        };
        if !self.has_any_work() {
            return t;
        }
        let (day, k) = sl.split(t);
        let (f, e) = self.work_span(day);
        if k > f && f < e {
            return sl.join(day, k.min(e));
        }
        let d = self.prev_work_day(day);
        sl.join(d, self.work_span(d).1)
    }

    /// Move `n` units of work (days, or slots in slot mode) forward (n > 0)
    /// or backward (n < 0) from instant `t`. Forward: the exclusive end after
    /// working `n` units from `t`. Backward: the start of the `n`-th unit
    /// before `t`. The cost doesn't grow with the distance.
    pub fn add_work_days(&self, t: NaiveDate, n: i64) -> NaiveDate {
        let Some(sl) = self.slots else {
            return self.day_add(t, n);
        };
        if n == 0 || !self.has_any_work() {
            return t;
        }
        let n = n.clamp(
            -4 * crate::MAX_WORK_DAYS * sl.per_day,
            4 * crate::MAX_WORK_DAYS * sl.per_day,
        );
        let (day, k) = sl.split(t);
        let (f, e) = self.work_span(day);
        if n > 0 {
            let here = if f < e { (e - k.max(f)).max(0) } else { 0 };
            if n <= here {
                return sl.join(day, k.max(f) + n);
            }
            let rest = n - here;
            let (last, before) = self.slot_day_forward(next(day), rest);
            sl.join(last, self.work_span(last).0 + rest - before)
        } else {
            let m = -n;
            let here = if f < e { (k.min(e) - f).max(0) } else { 0 };
            if m <= here {
                return sl.join(day, k.min(e) - m);
            }
            let rest = m - here;
            let (first, after) = self.slot_day_backward(day, rest);
            sl.join(first, self.work_span(first).1 - (rest - after))
        }
    }

    /// Units of work in `[a, b)`; negative when `b < a`.
    pub fn work_days_between(&self, a: NaiveDate, b: NaiveDate) -> i64 {
        let Some(sl) = self.slots else {
            return self.day_between(a, b);
        };
        if b < a {
            return -self.work_days_between(b, a);
        }
        let (da, ka) = sl.split(a);
        let (db, kb) = sl.split(b);
        let part = |day: NaiveDate, lo: i64, hi: i64| {
            let (f, e) = self.work_span(day);
            (hi.min(e) - lo.max(f)).max(0)
        };
        if da == db {
            return part(da, ka, kb);
        }
        part(da, ka, sl.per_day) + self.slots_in_days(next(da), db) + part(db, 0, kb)
    }

    /// Inclusive date for an exclusive finish instant: the last working day
    /// (or slot) before it.
    pub fn last_work_day(&self, finish: NaiveDate) -> NaiveDate {
        match self.slots {
            Some(_) => prev(self.snap_finish(finish)),
            None => self.day_last_work_day(finish),
        }
    }

    fn day_is_work(&self, d: NaiveDate) -> bool {
        match self.exceptions.get(&d) {
            Some(&w) => w,
            None => self.work_week[d.weekday().num_days_from_monday() as usize],
        }
    }

    fn day_has_work(&self) -> bool {
        self.work_week.iter().any(|&w| w) || self.exceptions.values().any(|&w| w)
    }

    /// First working day at or after `t`.
    fn day_snap_start(&self, t: NaiveDate) -> NaiveDate {
        if !self.day_has_work() {
            return t;
        }
        let mut d = t;
        for _ in 0..MAX_SCAN_DAYS {
            if self.day_is_work(d) {
                return d;
            }
            d = next(d);
        }
        t
    }

    /// Latest exclusive finish at or before `t` (the day before it is a working day).
    fn day_snap_finish(&self, t: NaiveDate) -> NaiveDate {
        if !self.day_has_work() {
            return t;
        }
        let mut d = t;
        for _ in 0..MAX_SCAN_DAYS {
            if self.day_is_work(prev(d)) {
                return d;
            }
            d = prev(d);
        }
        t
    }

    /// Move `n` working days forward (n > 0) or backward (n < 0) from instant `t`.
    /// Forward: returns the exclusive end after working `n` days from `t`.
    /// Backward: returns the start of the `n`-th working day before `t`.
    ///
    /// Short moves step day by day; long ones search with `day_between`,
    /// so the cost doesn't grow with the distance.
    fn day_add(&self, t: NaiveDate, n: i64) -> NaiveDate {
        if n == 0 || !self.day_has_work() {
            return t;
        }
        // Far beyond any real schedule; keeps the date maths from overflowing.
        let n = n.clamp(-4 * crate::MAX_WORK_DAYS, 4 * crate::MAX_WORK_DAYS);
        let per_week = self.work_days_per_week();
        if per_week == 0 {
            return self.add_exception_days(t, n);
        }
        let m = n.unsigned_abs() as i64;
        if m <= 32 {
            return self.walk_work_days(t, n);
        }
        // The m-th working day lies within this many days: each holiday
        // removes at most one working day from the weekly pattern.
        let holidays = self.exceptions.values().filter(|&&w| !w).count() as i64;
        let bound = ((m + holidays) / per_week + 1) * 7;
        if n > 0 {
            // Smallest k with m working days in [t, t + k).
            let (mut lo, mut hi) = (0i64, bound);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.count_forward(t, shift(t, mid)) >= m {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            shift(t, lo)
        } else {
            // Smallest k with m working days in [t - k, t).
            let (mut lo, mut hi) = (0i64, bound);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.count_forward(shift(t, -mid), t) >= m {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            shift(t, -lo)
        }
    }

    /// Day-by-day version of `day_add`, for short moves.
    fn walk_work_days(&self, t: NaiveDate, n: i64) -> NaiveDate {
        let mut d = t;
        let mut left = n.unsigned_abs();
        if n > 0 {
            while left > 0 {
                if self.day_is_work(d) {
                    left -= 1;
                }
                d = next(d);
            }
        } else {
            while left > 0 {
                d = prev(d);
                if self.day_is_work(d) {
                    left -= 1;
                }
            }
        }
        d
    }

    /// `day_add` for a calendar whose only working days are
    /// exceptions. Past the last (or before the first) of them, the rest of
    /// the move counts calendar days, rather than searching forever.
    fn add_exception_days(&self, t: NaiveDate, n: i64) -> NaiveDate {
        let m = n.unsigned_abs() as usize;
        if n > 0 {
            let days: Vec<NaiveDate> = self
                .exceptions
                .range(t..)
                .filter(|&(_, &w)| w)
                .map(|(&d, _)| d)
                .take(m)
                .collect();
            match days.last() {
                Some(&last) if days.len() == m => next(last),
                Some(&last) => shift(next(last), (m - days.len()) as i64),
                None => shift(t, m as i64),
            }
        } else {
            let days: Vec<NaiveDate> = self
                .exceptions
                .range(..t)
                .rev()
                .filter(|&(_, &w)| w)
                .map(|(&d, _)| d)
                .take(m)
                .collect();
            match days.last() {
                Some(&first) if days.len() == m => first,
                Some(&first) => shift(first, -((m - days.len()) as i64)),
                None => shift(t, -(m as i64)),
            }
        }
    }

    /// Working days in the weekly pattern (0–7).
    pub fn work_days_per_week(&self) -> i64 {
        self.work_week.iter().filter(|&&w| w).count() as i64
    }

    /// Working days in `[a, b)` for `a <= b`: whole weeks from the weekly
    /// pattern, then only the exceptions inside the range.
    fn count_forward(&self, a: NaiveDate, b: NaiveDate) -> i64 {
        let days = (b - a).num_days();
        if days <= 0 {
            return 0;
        }
        let first = a.weekday().num_days_from_monday() as i64;
        let mut count = days / 7 * self.work_days_per_week();
        for k in 0..days % 7 {
            if self.work_week[((first + k) % 7) as usize] {
                count += 1;
            }
        }
        for (d, &w) in self.exceptions.range(a..b) {
            let usual = self.work_week[d.weekday().num_days_from_monday() as usize];
            if w != usual {
                count += if w { 1 } else { -1 };
            }
        }
        count
    }

    /// Working days in `[a, b)`; negative when `b < a`.
    fn day_between(&self, a: NaiveDate, b: NaiveDate) -> i64 {
        if a <= b {
            self.count_forward(a, b)
        } else {
            -self.count_forward(b, a)
        }
    }

    /// Inclusive date for an exclusive finish instant: the last working day before it.
    fn day_last_work_day(&self, finish: NaiveDate) -> NaiveDate {
        prev(self.day_snap_finish(finish))
    }

    pub fn weekday_name(i: usize) -> &'static str {
        [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ]
        .get(i)
        .map(|w| match w {
            Weekday::Mon => "Mon",
            Weekday::Tue => "Tue",
            Weekday::Wed => "Wed",
            Weekday::Thu => "Thu",
            Weekday::Fri => "Fri",
            Weekday::Sat => "Sat",
            Weekday::Sun => "Sun",
        })
        .unwrap_or("?")
    }
}

pub fn next(d: NaiveDate) -> NaiveDate {
    d.checked_add_days(Days::new(1)).unwrap_or(d)
}

pub fn prev(d: NaiveDate) -> NaiveDate {
    d.checked_sub_days(Days::new(1)).unwrap_or(d)
}

/// `d` moved by `k` calendar days, stopping at the ends of the date range.
fn shift(d: NaiveDate, k: i64) -> NaiveDate {
    let step = Days::new(k.unsigned_abs());
    let moved = if k >= 0 {
        d.checked_add_days(step)
    } else {
        d.checked_sub_days(step)
    };
    moved.unwrap_or(if k >= 0 {
        NaiveDate::MAX
    } else {
        NaiveDate::MIN
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn five_working_days_from_monday_end_next_monday() {
        let c = Calendar::standard(1);
        // 2026-01-05 is a Monday.
        assert_eq!(c.add_work_days(d("2026-01-05"), 5), d("2026-01-10"));
        assert_eq!(c.snap_start(d("2026-01-10")), d("2026-01-12"));
        assert_eq!(c.last_work_day(d("2026-01-10")), d("2026-01-09"));
        assert_eq!(c.add_work_days(d("2026-01-12"), -5), d("2026-01-05"));
        assert_eq!(c.work_days_between(d("2026-01-05"), d("2026-01-12")), 5);
    }

    /// The original day-by-day definitions, as the reference.
    fn slow_add(c: &Calendar, t: NaiveDate, n: i64) -> NaiveDate {
        if n == 0 || !c.has_any_work() {
            return t;
        }
        // Step one unit at a time with the public (mode-aware) test.
        let mut d = t;
        let mut left = n.unsigned_abs();
        while left > 0 {
            if n > 0 {
                if c.is_work_day(d) {
                    left -= 1;
                }
                d = next(d);
            } else {
                d = prev(d);
                if c.is_work_day(d) {
                    left -= 1;
                }
            }
        }
        d
    }
    fn slow_between(c: &Calendar, a: NaiveDate, b: NaiveDate) -> i64 {
        let (lo, hi, sign) = if a <= b { (a, b, 1) } else { (b, a, -1) };
        let mut count = 0;
        let mut d = lo;
        while d < hi {
            if c.is_work_day(d) {
                count += 1;
            }
            d = next(d);
        }
        sign * count
    }

    #[test]
    fn fast_calendar_maths_matches_day_by_day() {
        let mut seed = 7u64;
        let mut rnd = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let base = d("2025-01-01");
        for _ in 0..300 {
            let mut c = Calendar::standard(1);
            for w in &mut c.work_week {
                *w = rnd(4) != 0;
            }
            if c.work_week.iter().all(|&w| !w) {
                c.work_week[rnd(7) as usize] = true;
            }
            for _ in 0..rnd(60) {
                let day = base + chrono::Duration::days(rnd(900) as i64);
                c.exceptions.insert(day, rnd(3) == 0);
            }
            for _ in 0..40 {
                let t = base + chrono::Duration::days(rnd(900) as i64);
                let n = rnd(400) as i64 - 200;
                assert_eq!(c.add_work_days(t, n), slow_add(&c, t, n), "{t} {n} {c:?}");
                let u = base + chrono::Duration::days(rnd(900) as i64);
                assert_eq!(c.work_days_between(t, u), slow_between(&c, t, u));
            }
        }
    }

    #[test]
    fn slot_calendar_maths_matches_slot_by_slot() {
        let mut seed = 11u64;
        let mut rnd = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let base = d("2025-01-01");
        let epoch = d("1900-01-01");
        for _ in 0..200 {
            let mut c = Calendar::standard(1);
            for w in &mut c.work_week {
                *w = rnd(4) != 0;
            }
            if c.work_week.iter().all(|&w| !w) {
                c.work_week[rnd(7) as usize] = true;
            }
            for _ in 0..rnd(40) {
                let day = base + chrono::Duration::days(rnd(200) as i64);
                c.exceptions.insert(day, rnd(3) == 0);
            }
            let from = rnd(30) as i64;
            let sl = Slots {
                epoch,
                per_day: 48,
                from,
                to: from + 1 + rnd(48 - from as u64) as i64,
            };
            c.slots = Some(sl);
            // Half the calendars have their own hours per weekday and on
            // some working exceptions (as P6 calendars can).
            if rnd(2) == 0 {
                let mut wt = WorkTimes::default();
                for wd in 0..7 {
                    if c.work_week[wd] {
                        wt.week[wd] = (rnd(16) as f64 * 0.5, 0.5 + rnd(30) as f64 * 0.5);
                    }
                }
                let work_days: Vec<NaiveDate> =
                    c.exceptions.iter().filter(|e| *e.1).map(|e| *e.0).collect();
                for day in work_days {
                    if rnd(2) == 0 {
                        wt.days
                            .insert(day, (rnd(20) as f64 * 0.5, 0.5 + rnd(16) as f64 * 0.5));
                    }
                }
                c.work_times = Some(wt);
            }
            let at = |rnd: &mut dyn FnMut(u64) -> u64| {
                sl.join(
                    base + chrono::Duration::days(rnd(200) as i64),
                    rnd(48) as i64,
                )
            };
            for _ in 0..30 {
                let t = at(&mut rnd);
                let n = rnd(600) as i64 - 300;
                assert_eq!(
                    c.add_work_days(t, n),
                    slow_add(&c, t, n),
                    "{t:?} {n} {sl:?} {:?}",
                    c.work_times
                );
                let u = at(&mut rnd);
                assert_eq!(c.work_days_between(t, u), slow_between(&c, t, u));
                // Snapping: the first working slot at/after, the latest finish at/before.
                let mut a = t;
                while !c.is_work_day(a) {
                    a = next(a);
                }
                assert_eq!(c.snap_start(t), a);
                let mut f = t;
                while !c.is_work_day(prev(f)) {
                    f = prev(f);
                }
                assert_eq!(c.snap_finish(t), f);
            }
        }
        // Slot and day agree on a 16-slot working day.
        let mut c = Calendar::standard(1);
        c.slots = Some(Slots {
            epoch,
            per_day: 48,
            from: 16,
            to: 32,
        });
        let sl = c.slots.unwrap();
        let mon = d("2026-03-02");
        // 1.5 days from Monday 08:00 ends Tuesday 12:00.
        assert_eq!(
            c.add_work_days(sl.join(mon, 16), 24),
            sl.join(d("2026-03-03"), 24)
        );
        // Friday 12:00 plus 1 day ends Monday 12:00.
        assert_eq!(
            c.add_work_days(sl.join(d("2026-03-06"), 24), 16),
            sl.join(mon + chrono::Duration::days(7), 24)
        );
        assert_eq!(
            c.last_work_day(sl.join(d("2026-03-03"), 24)),
            sl.join(d("2026-03-03"), 23)
        );
    }

    #[test]
    fn calendar_with_only_exception_days_does_not_hang() {
        let mut c = Calendar::standard(1);
        c.work_week = [false; 7];
        c.exceptions.insert(d("2026-01-07"), true);
        c.exceptions.insert(d("2026-01-09"), true);
        // Two working days exist: the move ends after the second.
        assert_eq!(c.add_work_days(d("2026-01-01"), 2), d("2026-01-10"));
        // Five requested: the last three count as calendar days.
        assert_eq!(c.add_work_days(d("2026-01-01"), 5), d("2026-01-13"));
        assert_eq!(c.add_work_days(d("2026-01-10"), -2), d("2026-01-07"));
        assert_eq!(c.add_work_days(d("2026-01-10"), -3), d("2026-01-06"));
        assert_eq!(c.work_days_between(d("2026-01-01"), d("2026-02-01")), 2);
    }

    #[test]
    fn holidays_are_skipped() {
        let mut c = Calendar::standard(1);
        c.exceptions.insert(d("2026-01-07"), false);
        assert_eq!(c.add_work_days(d("2026-01-05"), 3), d("2026-01-09"));
        assert_eq!(c.snap_start(d("2026-01-07")), d("2026-01-08"));
    }
}
