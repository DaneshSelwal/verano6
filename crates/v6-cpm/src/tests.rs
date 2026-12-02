use super::*;
use v6_core::{Activity, Constraint, Project, Relationship};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// Data date Monday 2026-01-05, standard Mon–Fri calendar.
fn project() -> Schedule {
    Schedule::new(Project {
        id: 1,
        code: "T".into(),
        name: "Test".into(),
        data_date: d("2026-01-05"),
        default_calendar: None,
    })
}

fn rel(p: u64, s: u64, kind: RelType, lag: i64) -> Relationship {
    Relationship {
        predecessor: p,
        successor: s,
        kind,
        lag_days: lag,
    }
}

fn fs(p: u64, s: u64) -> Relationship {
    rel(p, s, RelType::FinishToStart, 0)
}

#[test]
fn chain_crosses_weekend() {
    let mut s = project();
    s.activities.push(Activity::new(1, "A", "Dig", 3));
    s.activities.push(Activity::new(2, "B", "Pour", 4));
    s.relationships.push(fs(1, 2));
    let r = schedule(&s).unwrap();
    let a = &r.activities[&1];
    let b = &r.activities[&2];
    assert_eq!((a.start, a.finish), (d("2026-01-05"), d("2026-01-07")));
    assert_eq!((b.start, b.finish), (d("2026-01-08"), d("2026-01-13")));
    assert_eq!(r.project_finish_date, d("2026-01-13"));
    assert!(a.critical && b.critical);
    assert_eq!(b.total_float, Some(0));
}

#[test]
fn parallel_path_has_float() {
    let mut s = project();
    s.activities.push(Activity::new(1, "A", "Long", 10));
    s.activities.push(Activity::new(2, "B", "Short", 3));
    s.activities.push(Activity::new(3, "C", "Finish", 1));
    s.relationships.extend([fs(1, 3), fs(2, 3)]);
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].total_float, Some(7));
    assert_eq!(r.activities[&2].free_float, Some(7));
    assert!(!r.activities[&2].critical);
    assert!(r.activities[&1].critical);
    // Late dates of the short path line up with the long one.
    assert_eq!(r.activities[&2].late_start_date, d("2026-01-14"));
    assert_eq!(r.activities[&2].late_finish_date, d("2026-01-16"));
}

#[test]
fn lags_and_relationship_types() {
    let mut s = project();
    s.activities.push(Activity::new(1, "A", "A", 5));
    s.activities.push(Activity::new(2, "B", "SS+2", 5));
    s.activities.push(Activity::new(3, "C", "FF+1", 2));
    s.activities.push(Activity::new(4, "D", "FS+2", 1));
    s.relationships.push(rel(1, 2, RelType::StartToStart, 2));
    s.relationships.push(rel(1, 3, RelType::FinishToFinish, 1));
    s.relationships.push(rel(1, 4, RelType::FinishToStart, 2));
    let r = schedule(&s).unwrap();
    // A: Mon 5 – Fri 9.
    assert_eq!(r.activities[&2].start, d("2026-01-07")); // Wed
    assert_eq!(r.activities[&2].finish, d("2026-01-13"));
    assert_eq!(r.activities[&3].finish, d("2026-01-12")); // A finish + 1 day
    assert_eq!(r.activities[&3].start, d("2026-01-09"));
    assert_eq!(r.activities[&4].start, d("2026-01-14")); // Mon/Tue lag, start Wed
}

#[test]
fn negative_lag_overlaps() {
    let mut s = project();
    s.activities.push(Activity::new(1, "A", "A", 5));
    s.activities.push(Activity::new(2, "B", "B", 2));
    s.relationships.push(rel(1, 2, RelType::FinishToStart, -2));
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].start, d("2026-01-08"));
}

#[test]
fn milestones() {
    let mut s = project();
    let mut start = Activity::new(1, "M0", "Start", 0);
    start.kind = ActivityKind::StartMilestone;
    let mut fin = Activity::new(3, "M1", "Finish", 0);
    fin.kind = ActivityKind::FinishMilestone;
    s.activities
        .extend([start, Activity::new(2, "A", "Work", 5), fin]);
    s.relationships.extend([fs(1, 2), fs(2, 3)]);
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].start, d("2026-01-05"));
    assert_eq!(r.activities[&3].finish, d("2026-01-09"));
    assert_eq!(r.activities[&3].total_float, Some(0));
    assert!(r.activities.values().all(|a| a.critical));
}

#[test]
fn start_no_earlier_than_and_finish_by() {
    let mut s = project();
    let mut a = Activity::new(1, "A", "A", 2);
    a.constraints.push(Constraint {
        kind: ConstraintKind::StartOnOrAfter,
        date: Some(d("2026-01-14")),
    });
    let mut b = Activity::new(2, "B", "B", 3);
    b.constraints.push(Constraint {
        kind: ConstraintKind::FinishOnOrBefore,
        date: Some(d("2026-01-07")),
    });
    s.activities.extend([a, b]);
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].start, d("2026-01-14"));
    // B finishes Wed 7th exactly on its deadline: zero float.
    assert_eq!(r.activities[&2].total_float, Some(0));
}

#[test]
fn deadline_too_early_gives_negative_float() {
    let mut s = project();
    let mut a = Activity::new(1, "A", "A", 5);
    a.constraints.push(Constraint {
        kind: ConstraintKind::FinishOnOrBefore,
        date: Some(d("2026-01-07")),
    });
    s.activities.push(a);
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].total_float, Some(-2));
    assert!(r.warnings.contains(&Warning::NegativeFloat(1, -2)));
}

#[test]
fn progress_against_data_date() {
    let mut s = project();
    s.project.data_date = d("2026-01-12");
    let mut a = Activity::new(1, "A", "Done", 3);
    a.status = Status::Completed;
    a.actual_start = Some(d("2026-01-05"));
    a.actual_finish = Some(d("2026-01-07"));
    let mut b = Activity::new(2, "B", "Underway", 5);
    b.status = Status::InProgress;
    b.actual_start = Some(d("2026-01-08"));
    b.remaining_days = 2;
    let c = Activity::new(3, "C", "Next", 1);
    s.activities.extend([a, b, c]);
    s.relationships.extend([fs(1, 2), fs(2, 3)]);
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].total_float, None);
    assert_eq!(r.activities[&2].start, d("2026-01-08"));
    assert_eq!(r.activities[&2].finish, d("2026-01-13")); // 2 days from data date
    assert_eq!(r.activities[&3].start, d("2026-01-14"));
}

#[test]
fn loop_is_reported() {
    let mut s = project();
    s.activities.extend([
        Activity::new(1, "A", "A", 1),
        Activity::new(2, "B", "B", 1),
        Activity::new(3, "C", "C", 1),
    ]);
    s.relationships.extend([fs(1, 2), fs(2, 3), fs(3, 2)]);
    match schedule(&s) {
        Err(CpmError::Loop(mut ids)) => {
            ids.sort();
            assert_eq!(ids, vec![2, 3]);
        }
        other => panic!("expected loop, got {other:?}"),
    }
}

#[test]
fn driving_relationship_has_zero_gap() {
    let mut s = project();
    s.activities.extend([
        Activity::new(1, "A", "A", 5),
        Activity::new(2, "B", "B", 2),
        Activity::new(3, "C", "C", 1),
    ]);
    s.relationships.extend([fs(1, 3), fs(2, 3)]);
    let r = schedule(&s).unwrap();
    assert_eq!(r.relationship_gaps, vec![Some(0), Some(3)]);
}

#[test]
fn comparison_flags_differences() {
    let mut s = project();
    let mut a = Activity::new(1, "A", "A", 3);
    a.reference = Some(v6_core::ReferenceDates {
        early_start: Some(d("2026-01-05")),
        early_finish: Some(d("2026-01-08")), // wrong on purpose
        total_float_days: Some(0.0),
        ..Default::default()
    });
    s.activities.push(a);
    let r = schedule(&s).unwrap();
    let c = compare::compare(&s, &r);
    assert_eq!(c.compared, 1);
    assert_eq!(c.matched, 0);
    assert_eq!(c.mismatches.len(), 1);
    assert_eq!(c.mismatches[0].field, compare::Field::EarlyFinish);
}
