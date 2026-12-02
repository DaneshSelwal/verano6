use chrono::{Datelike, Days, NaiveDate, Weekday};
use std::collections::BTreeMap;

use crate::CalendarId;

/// A working-day calendar: a weekly pattern plus dated exceptions.
#[derive(Debug, Clone)]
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
    pub fn add_work_days(&self, t: NaiveDate, n: i64) -> NaiveDate {
        if n == 0 || !self.has_any_work() {
            return t;
        }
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

    /// Working days in `[a, b)`; negative when `b < a`.
    pub fn work_days_between(&self, a: NaiveDate, b: NaiveDate) -> i64 {
        if a == b {
            return 0;
        }
        let (lo, hi, sign) = if a < b { (a, b, 1) } else { (b, a, -1) };
        let mut count = 0;
        let mut d = lo;
        while d < hi {
            if self.is_work_day(d) {
                count += 1;
            }
            d = next(d);
        }
        sign * count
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

    #[test]
    fn holidays_are_skipped() {
        let mut c = Calendar::standard(1);
        c.exceptions.insert(d("2026-01-07"), false);
        assert_eq!(c.add_work_days(d("2026-01-05"), 3), d("2026-01-09"));
        assert_eq!(c.snap_start(d("2026-01-07")), d("2026-01-08"));
    }
}
