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
        }
    }

    pub fn is_work_day(&self, d: NaiveDate) -> bool {
        match self.exceptions.get(&d) {
            Some(&w) => w,
            None => self.work_week[d.weekday().num_days_from_monday() as usize],
        }
    }

    fn has_any_work(&self) -> bool {
        self.work_week.iter().any(|&w| w) || self.exceptions.values().any(|&w| w)
    }

    /// First working day at or after `t`.
    pub fn snap_start(&self, t: NaiveDate) -> NaiveDate {
        if !self.has_any_work() {
            return t;
        }
        let mut d = t;
        for _ in 0..MAX_SCAN_DAYS {
            if self.is_work_day(d) {
                return d;
            }
            d = next(d);
        }
        t
    }

    /// Latest exclusive finish at or before `t` (the day before it is a working day).
    pub fn snap_finish(&self, t: NaiveDate) -> NaiveDate {
        if !self.has_any_work() {
            return t;
        }
        let mut d = t;
        for _ in 0..MAX_SCAN_DAYS {
            if self.is_work_day(prev(d)) {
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
    /// Short moves step day by day; long ones search with [`Self::work_days_between`],
    /// so the cost doesn't grow with the distance.
    pub fn add_work_days(&self, t: NaiveDate, n: i64) -> NaiveDate {
        if n == 0 || !self.has_any_work() {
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

    /// Day-by-day version of [`Self::add_work_days`], for short moves.
    fn walk_work_days(&self, t: NaiveDate, n: i64) -> NaiveDate {
        let mut d = t;
        let mut left = n.unsigned_abs();
        if n > 0 {
            while left > 0 {
                if self.is_work_day(d) {
                    left -= 1;
                }
                d = next(d);
            }
        } else {
            while left > 0 {
                d = prev(d);
                if self.is_work_day(d) {
                    left -= 1;
                }
            }
        }
        d
    }

    /// [`Self::add_work_days`] for a calendar whose only working days are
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
    pub fn work_days_between(&self, a: NaiveDate, b: NaiveDate) -> i64 {
        if a <= b {
            self.count_forward(a, b)
        } else {
            -self.count_forward(b, a)
        }
    }

    /// Inclusive date for an exclusive finish instant: the last working day before it.
    pub fn last_work_day(&self, finish: NaiveDate) -> NaiveDate {
        prev(self.snap_finish(finish))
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
        c.walk_work_days(t, n)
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
