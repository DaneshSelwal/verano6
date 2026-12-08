//! Time every stage of V6 on large synthetic schedules, to catch slow code.
//!
//! cargo run --release -p v6-xer --example stress -- [activities ...] [--write out.xer]
//!
//! `--write` also saves the last schedule as an XER file (to try in the app).
//!
//! Each schedule has WBS groups of 50 activities, 1–3 links per activity
//! (mixed types and lags), 10% completed and 5% in progress, holidays, a few
//! constraints, and one resource assignment per activity on 25 resources.

use chrono::{Duration, NaiveDate};
use std::time::Instant;
use v6_core::{
    Activity, Assignment, Calendar, Constraint, ConstraintKind, Project, RelType, Relationship,
    Resource, ResourceKind, Schedule, Status, Wbs,
};
use v6_xer::{XerFile, load_schedule, new_xer, update_xer};

/// Small deterministic random numbers (no dependency needed).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n.max(1)
    }
}

fn build(n: usize) -> Schedule {
    let d0 = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
    let mut s = Schedule::new(Project {
        id: 1,
        code: "STRESS".into(),
        name: "Stress test".into(),
        data_date: d0 + Duration::days(60),
        default_calendar: Some(1),
        must_finish_by: None,
    });
    let mut cal = Calendar::standard(1);
    for k in 0..40 {
        cal.exceptions.insert(d0 + Duration::days(k * 37), false);
    }
    s.calendars = vec![cal];
    s.wbs.push(Wbs {
        id: 1,
        parent: None,
        code: "STRESS".into(),
        name: "Stress test".into(),
        seq: 0,
    });
    let groups = n.div_ceil(50);
    for g in 0..groups {
        s.wbs.push(Wbs {
            id: 10 + g as u64,
            parent: Some(1),
            code: format!("G{g}"),
            name: format!("Group {g}"),
            seq: g as i64,
        });
    }
    for r in 0..25u64 {
        s.resources.push(Resource {
            id: 1000 + r,
            code: format!("R{r}"),
            name: format!("Crew {r}"),
            kind: ResourceKind::Labor,
            max_units_per_day: Some(3.0),
            calendar: None,
        });
    }
    let mut rng = Lcg(42);
    for i in 0..n {
        let id = 100_000 + i as u64;
        let mut a = Activity::new(
            id,
            format!("A{:06}", i * 10),
            format!("Activity {i}"),
            1 + rng.next(15) as i64,
        );
        a.wbs = Some(10 + (i / 50) as u64);
        a.calendar = Some(1);
        if i < n / 10 {
            a.status = Status::Completed;
            a.actual_start = Some(d0 + Duration::days((i % 50) as i64));
            a.actual_finish = Some(d0 + Duration::days((i % 50) as i64 + 3));
        } else if i < n * 15 / 100 {
            a.status = Status::InProgress;
            a.actual_start = Some(d0 + Duration::days(55));
            a.remaining_days = 1 + rng.next(5) as i64;
        }
        if rng.next(40) == 0 {
            a.constraints.push(Constraint {
                kind: ConstraintKind::StartOnOrAfter,
                date: Some(d0 + Duration::days(60 + rng.next(400) as i64)),
            });
        }
        s.activities.push(a);
        if i > 0 {
            let links = 1 + rng.next(3);
            for _ in 0..links {
                let back = 1 + rng.next(60.min(i as u64));
                let kind = match rng.next(10) {
                    0 => RelType::StartToStart,
                    1 => RelType::FinishToFinish,
                    _ => RelType::FinishToStart,
                };
                let pred = 100_000 + i as u64 - back;
                if s.relationships
                    .iter()
                    .rev()
                    .take(8)
                    .any(|r| r.predecessor == pred && r.successor == id)
                {
                    continue;
                }
                s.relationships.push(Relationship {
                    predecessor: pred,
                    successor: id,
                    kind,
                    lag_days: rng.next(4) as i64 - 1,
                });
            }
        }
        s.assignments.push(Assignment {
            activity: id,
            resource: 1000 + rng.next(25),
            units_per_day: 1.0,
        });
    }
    s
}

fn time<T>(label: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    println!(
        "  {label:<28} {:>9.1} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let write = args
        .iter()
        .position(|a| a == "--write")
        .and_then(|i| args.get(i + 1).cloned());
    let sizes: Vec<usize> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let sizes = if sizes.is_empty() {
        vec![1_000, 5_000, 20_000]
    } else {
        sizes
    };
    for n in sizes {
        let s = build(n);
        println!(
            "{n} activities, {} relationships, {} assignments",
            s.relationships.len(),
            s.assignments.len()
        );
        let r = time("schedule (CPM)", || v6_cpm::schedule(&s).expect("schedule"));
        let u = time("resource usage", || v6_cpm::level::usage(&s, &r));
        time("overloads", || v6_cpm::level::overloads(&s, &u));
        time("compare", || v6_cpm::compare::compare(&s, &r));
        time("schedule checks", || {
            v6_cpm::check::check_schedule(&s, &r, Default::default())
        });
        let (lr, _) = time("level resources", || {
            v6_cpm::level::level(&s, &s.level).expect("level")
        });
        let x = time("new XER", || new_xer(&s, Some(&lr)));
        let bytes = time("XER to bytes", || x.to_bytes());
        println!("  ({:.1} MB)", bytes.len() as f64 / 1e6);
        let x2 = time("parse XER", || XerFile::parse(&bytes).expect("parse"));
        let s2 = time("load schedule", || load_schedule(&x2).expect("load"));
        assert_eq!(s2.activities.len(), s.activities.len());
        assert_eq!(s2.relationships.len(), s.relationships.len());
        let mut x3 = x2.clone();
        time("update XER (save)", || update_xer(&mut x3, &s2, &r));
        if let Some(path) = &write {
            std::fs::write(path, &bytes).expect("write");
            println!("  wrote {path}");
        }
        println!();
    }
}
