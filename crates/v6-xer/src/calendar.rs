//! Parser for the `clndr_data` field of the CALENDAR table.
//!
//! The field is a nested structure of nodes shaped like
//! `(0||Name(params)(children))`. The parts V6 uses:
//! - `DaysOfWeek`: children named `1`…`7` (1 = Sunday). A day with work-period
//!   children (`s|08:00|f|17:00`) is a working day; an empty one is not.
//! - `Exceptions`: children with params `d|<serial>`, a day count from
//!   1899-12-30. With work periods it is an extra working day, otherwise a
//!   holiday.

use chrono::{Days, NaiveDate};
use v6_core::Calendar;

#[derive(Debug, Default)]
struct Node {
    name: String,
    params: String,
    children: Vec<Node>,
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == 0x7f)
        {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        self.skip_ws();
        (self.s.get(self.i) == Some(&c)).then(|| self.i += 1)
    }

    fn until(&mut self, stop: u8) -> String {
        let start = self.i;
        while self.i < self.s.len() && self.s[self.i] != stop {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[start..self.i])
            .trim()
            .to_owned()
    }

    /// `(0||Name(params)(children))`
    fn node(&mut self) -> Option<Node> {
        self.eat(b'(')?;
        let _index = self.until(b'|');
        self.eat(b'|')?;
        self.eat(b'|')?;
        let name = self.until(b'(');
        self.eat(b'(')?;
        let params = self.until(b')');
        self.eat(b')')?;
        self.eat(b'(')?;
        let mut children = Vec::new();
        loop {
            self.skip_ws();
            match self.s.get(self.i) {
                Some(b'(') => children.push(self.node()?),
                Some(b')') => {
                    self.i += 1;
                    break;
                }
                _ => return None,
            }
        }
        self.eat(b')')?;
        Some(Node {
            name,
            params,
            children,
        })
    }
}

fn find<'a>(n: &'a Node, name: &str) -> Option<&'a Node> {
    if n.name == name {
        return Some(n);
    }
    n.children.iter().find_map(|c| find(c, name))
}

fn has_work(n: &Node) -> bool {
    n.children
        .iter()
        .any(|c| c.params.contains("s|") || has_work(c))
}

/// Apply `clndr_data` to `cal`. Returns false (leaving the defaults) if the
/// data cannot be read.
pub fn apply_clndr_data(cal: &mut Calendar, data: &str) -> bool {
    let mut p = Parser {
        s: data.as_bytes(),
        i: 0,
    };
    let Some(root) = p.node() else { return false };
    let Some(days) = find(&root, "DaysOfWeek") else {
        return false;
    };
    let mut week = [false; 7];
    let mut seen = false;
    for day in &days.children {
        if let Ok(n @ 1..=7) = day.name.parse::<usize>() {
            // 1 = Sunday … 7 = Saturday → Monday-based index.
            week[(n + 5) % 7] = has_work(day);
            seen = true;
        }
    }
    if !seen {
        return false;
    }
    cal.work_week = week;
    if let Some(ex) = find(&root, "Exceptions") {
        let epoch = NaiveDate::from_ymd_opt(1899, 12, 30).expect("valid epoch");
        for e in &ex.children {
            let Some(serial) = e
                .params
                .strip_prefix("d|")
                .and_then(|v| v.trim().parse::<u64>().ok())
            else {
                continue;
            };
            if let Some(date) = epoch.checked_add_days(Days::new(serial)) {
                cal.exceptions.insert(date, has_work(e));
            }
        }
    }
    true
}

/// Write a calendar back out as `clndr_data` (8-hour days as 8:00–12:00,
/// 13:00–17:00; other lengths as one block from 8:00).
pub fn to_clndr_data(cal: &Calendar) -> String {
    let h = cal.hours_per_day.clamp(0.25, 24.0);
    let work = if (h - 8.0).abs() < 1e-9 {
        "(0||0(s|08:00|f|12:00)()) (0||1(s|13:00|f|17:00)())".to_string()
    } else {
        // One block of `h` hours, from 08:00 when it fits in the day.
        let start = if h <= 16.0 { 8.0 } else { 24.0 - h };
        let hm = |t: f64| {
            let m = (t * 60.0).round() as i64;
            format!("{:02}:{:02}", m / 60 % 24, m % 60)
        };
        format!("(0||0(s|{}|f|{})())", hm(start), hm(start + h))
    };
    let mut days = String::new();
    for n in 1..=7usize {
        let w = cal.work_week[(n + 5) % 7];
        days.push_str(&format!(
            "(0||{n}()({})) ",
            if w { work.as_str() } else { "" }
        ));
    }
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30).expect("valid epoch");
    let mut ex = String::new();
    for (i, (date, &w)) in cal.exceptions.iter().enumerate() {
        let serial = (*date - epoch).num_days();
        ex.push_str(&format!(
            "(0||{i}(d|{serial})({})) ",
            if w { work.as_str() } else { "" }
        ));
    }
    format!(
        "(0||CalendarData()((0||DaysOfWeek()({days}))(0||VIEW(ShowTotal|Y)())(0||Exceptions()({ex}))))"
    )
}
