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
        must_finish_by: None,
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

// ---------- Schedule options and summary activities ----------

fn act(id: u64, dur: i64) -> Activity {
    Activity::new(id, format!("A{id}"), format!("Activity {id}"), dur)
}

#[test]
fn level_of_effort_spans_its_links_and_drives_nothing() {
    let mut s = project();
    s.activities.extend([act(1, 3), act(2, 4)]);
    let mut loe = act(3, 1);
    loe.kind = ActivityKind::LevelOfEffort;
    s.activities.push(loe);
    s.relationships.extend([
        fs(1, 2),
        rel(1, 3, RelType::StartToStart, 0),
        rel(3, 2, RelType::FinishToFinish, 0),
    ]);
    let r = schedule(&s).unwrap();
    let l = &r.activities[&3];
    assert_eq!((l.start, l.finish), (d("2026-01-05"), d("2026-01-13")));
    // B is untouched by the LOE link and the project still ends with B.
    assert_eq!(r.activities[&2].start, d("2026-01-08"));
    assert_eq!(r.project_finish_date, d("2026-01-13"));
    assert!(
        !r.warnings
            .iter()
            .any(|w| matches!(w, Warning::Unsupported(..)))
    );
}

#[test]
fn wbs_summary_spans_its_wbs_and_ignores_its_links() {
    use v6_core::Wbs;
    let mut s = project();
    for (id, parent) in [(10, None), (11, Some(10))] {
        s.wbs.push(Wbs {
            id,
            parent,
            code: format!("W{id}"),
            name: format!("W{id}"),
            seq: 0,
        });
    }
    let mut a = act(1, 3);
    a.wbs = Some(11);
    let mut b = act(2, 4);
    b.wbs = Some(10);
    let mut w = act(3, 1);
    w.kind = ActivityKind::WbsSummary;
    w.wbs = Some(10);
    s.activities.extend([a, b, w]);
    s.relationships
        .extend([fs(1, 2), rel(1, 3, RelType::FinishToStart, 20)]);
    let r = schedule(&s).unwrap();
    let w = &r.activities[&3];
    assert_eq!((w.start, w.finish), (d("2026-01-05"), d("2026-01-13")));
    assert_eq!(r.relationship_gaps[1], None);
}

#[test]
fn as_late_as_possible_uses_free_float() {
    let mut s = project();
    let mut b = act(2, 2);
    b.constraints.push(Constraint {
        kind: ConstraintKind::AsLateAsPossible,
        date: None,
    });
    s.activities.extend([act(1, 3), b, act(3, 1)]);
    s.relationships.extend([fs(1, 3), fs(2, 3)]);
    let r = schedule(&s).unwrap();
    let b = &r.activities[&2];
    assert_eq!((b.start, b.finish), (d("2026-01-06"), d("2026-01-07")));
    assert_eq!(b.free_float, Some(0));
    assert_eq!(r.activities[&3].start, d("2026-01-08"));
}

#[test]
fn critical_by_float_limit_longest_path_and_must_finish_by() {
    let mut s = project();
    s.activities.extend([act(1, 10), act(2, 3), act(3, 1)]);
    s.relationships.extend([fs(1, 3), fs(2, 3)]);
    s.options.critical = CriticalBy::TotalFloat(7.0);
    assert!(schedule(&s).unwrap().activities[&2].critical);
    s.options.critical = CriticalBy::TotalFloat(6.0);
    assert!(!schedule(&s).unwrap().activities[&2].critical);

    // A later must-finish-by date gives the whole network float…
    s.options.critical = CriticalBy::default();
    s.project.must_finish_by = Some(d("2026-01-30"));
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].total_float, Some(9));
    assert!(r.activities.values().all(|a| !a.critical));
    // …but the longest path is still the longest path.
    s.options.critical = CriticalBy::LongestPath;
    let r = schedule(&s).unwrap();
    assert!(r.activities[&1].critical && r.activities[&3].critical);
    assert!(!r.activities[&2].critical);
}

#[test]
fn open_ended_activities_can_be_made_critical() {
    let mut s = project();
    s.activities.extend([act(1, 10), act(2, 3)]);
    assert_eq!(schedule(&s).unwrap().activities[&2].total_float, Some(7));
    s.options.open_ended_critical = true;
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].total_float, Some(0));
    assert!(r.activities[&2].critical);
}

#[test]
fn lag_calendar_choice() {
    let mut s = project();
    s.activities.extend([act(1, 1), act(2, 1)]);
    s.relationships.push(rel(1, 2, RelType::FinishToStart, 5));
    // Predecessor calendar by default, like P6.
    assert_eq!(s.options.lag_calendar, LagCalendar::Predecessor);
    assert_eq!(schedule(&s).unwrap().activities[&2].start, d("2026-01-13"));
    s.options.lag_calendar = LagCalendar::TwentyFourHour;
    // Five calendar days after Tuesday is Sunday; work resumes Monday.
    assert_eq!(schedule(&s).unwrap().activities[&2].start, d("2026-01-12"));
}

#[test]
fn expected_finish_sets_the_remaining_duration() {
    let mut s = project();
    let mut a = act(1, 5);
    a.expected_finish = Some(d("2026-01-06"));
    s.activities.push(a);
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].finish, d("2026-01-06"));
    s.options.use_expected_finish = false;
    assert_eq!(schedule(&s).unwrap().activities[&1].finish, d("2026-01-09"));
}

#[test]
fn suspended_work_waits_for_the_resume_date() {
    let started = |sus: &str, res: &str| {
        let mut s = project();
        let mut a = act(1, 8);
        a.status = Status::InProgress;
        a.actual_start = Some(d("2025-12-29"));
        a.remaining_days = 3;
        a.suspend = Some(d(sus));
        a.resume = Some(d(res));
        s.activities.push(a);
        schedule(&s).unwrap().activities[&1].finish
    };
    // Suspended now: three days from the resume date.
    assert_eq!(started("2026-01-01", "2026-01-12"), d("2026-01-14"));
    // Suspension to come: two days now, the last one after the break.
    assert_eq!(started("2026-01-07", "2026-01-12"), d("2026-01-12"));
}

#[test]
fn retained_logic_versus_progress_override() {
    let mut s = project();
    let mut b = act(2, 4);
    b.status = Status::InProgress;
    b.actual_start = Some(d("2025-12-31"));
    b.remaining_days = 2;
    s.activities.extend([act(1, 5), b]);
    s.relationships.push(fs(1, 2));
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].finish, d("2026-01-13"));
    s.options.progress = ProgressLogic::ProgressOverride;
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].finish, d("2026-01-06"));
}

#[test]
fn start_to_start_lag_from_early_start() {
    let mut s = project();
    let mut a = act(2, 10);
    a.status = Status::InProgress;
    a.actual_start = Some(d("2025-12-29"));
    a.remaining_days = 5;
    s.activities.extend([act(1, 3), a, act(3, 2)]);
    s.relationships
        .extend([fs(1, 2), rel(2, 3, RelType::StartToStart, 4)]);
    // Early start is the default, like P6.
    assert!(s.options.ss_lag_from_early_start);
    // From the actual start the lag is long gone.
    s.options.ss_lag_from_early_start = false;
    assert_eq!(schedule(&s).unwrap().activities[&3].start, d("2026-01-05"));
    // From the early start, the successor waits for A's remaining work.
    s.options.ss_lag_from_early_start = true;
    assert_eq!(schedule(&s).unwrap().activities[&3].start, d("2026-01-08"));
}

#[test]
fn mandatory_start_on_a_weekend_moves_to_working_time() {
    let mut s = project();
    let mut a = act(1, 2);
    a.constraints.push(Constraint {
        kind: ConstraintKind::MandatoryStart,
        date: Some(d("2026-01-10")),
    });
    s.activities.push(a);
    let r = schedule(&s).unwrap();
    let a = &r.activities[&1];
    // Early: Monday 08:00. Late: the end of Friday, which is the same
    // point in working time, so there is no float either way.
    assert_eq!(a.start, d("2026-01-12"));
    assert_eq!(a.late_start_date, d("2026-01-09"));
    assert_eq!(a.total_float, Some(0));
}

#[test]
fn unlinked_milestones_sit_at_the_ends_of_the_day() {
    // As in P6: an unlinked start milestone's late date is the end of the
    // project's last day, and an unlinked finish milestone sits at the
    // start of the data date. Both have the project's full length as float.
    let mut s = project();
    s.activities.push(act(1, 8));
    let mut start = Activity::new(2, "S", "Start", 0);
    start.kind = ActivityKind::StartMilestone;
    let mut finish = Activity::new(3, "F", "Finish", 0);
    finish.kind = ActivityKind::FinishMilestone;
    s.activities.extend([start, finish]);
    let r = schedule(&s).unwrap();
    for id in [2, 3] {
        let m = &r.activities[&id];
        assert_eq!(m.start, d("2026-01-05"), "{id}");
        assert_eq!(m.late_start_date, d("2026-01-14"), "{id}");
        assert_eq!(m.total_float, Some(8), "{id}");
        assert_eq!(m.total_float_exact, Some(8.0), "{id}");
    }
}

#[test]
fn negative_start_to_start_lag_keeps_its_day() {
    // B may start a day before A, so A may start as late as the end of B's
    // first day: one day of float for A (whole-day rounding gave none).
    let mut s = project();
    s.activities.push(act(1, 1));
    s.activities.push(act(2, 5));
    s.relationships.push(rel(1, 2, RelType::StartToStart, -1));
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].start, d("2026-01-05"));
    assert_eq!(r.activities[&1].total_float, Some(1));
}

#[test]
fn progress_override_frees_predecessors_of_started_work() {
    let mut s = project();
    // A is in progress; its successor B started out of sequence.
    let mut a = act(1, 4);
    a.status = Status::InProgress;
    a.actual_start = Some(d("2025-12-31"));
    a.remaining_days = 3;
    let mut b = act(2, 12);
    b.status = Status::InProgress;
    b.actual_start = Some(d("2026-01-02"));
    b.remaining_days = 10;
    s.activities.extend([a, b]);
    s.relationships.push(fs(1, 2));
    // Retained logic: B's remaining work waits for A, so A is critical.
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].finish, d("2026-01-21"));
    assert_eq!(r.activities[&1].total_float, Some(0));
    // Progress override: B carries on from the data date and doesn't hold A
    // back, so A floats to the project finish (P6 does the same).
    s.options.progress = ProgressLogic::ProgressOverride;
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&2].finish, d("2026-01-16"));
    assert_eq!(r.activities[&1].total_float, Some(7));
}

#[test]
fn multiple_float_paths() {
    // A(5) → D(2) → E(1); B(3) → D; C(2) → E.
    let mut s = project();
    for (id, dur) in [(1, 5), (2, 3), (3, 2), (4, 2), (5, 1)] {
        s.activities.push(act(id, dur));
    }
    s.relationships
        .extend([fs(1, 4), fs(2, 4), fs(4, 5), fs(3, 5)]);
    for by_total_float in [true, false] {
        s.options.float_paths.by_total_float = by_total_float;
        let r = schedule(&s).unwrap();
        let p = paths::float_paths(&s, &r);
        assert_eq!(paths::end_activity(&s, &r), Some(5));
        assert_eq!(p[&1], (1, 1), "{by_total_float}");
        assert_eq!(p[&4], (1, 2));
        assert_eq!(p[&5], (1, 3));
        assert_eq!(p[&2], (2, 1));
        assert_eq!(p[&3], (3, 1));
    }
    // At most two paths.
    s.options.float_paths.max_paths = 2;
    let r = schedule(&s).unwrap();
    let p = paths::float_paths(&s, &r);
    assert!(!p.contains_key(&3));
    // Paths to D: C and E don't lead there.
    s.options.float_paths.max_paths = 0;
    s.options.float_paths.end = Some(4);
    let p = paths::float_paths(&s, &r);
    assert_eq!(p.len(), 3);
    assert_eq!((p[&1], p[&4], p[&2]), ((1, 1), (1, 2), (2, 1)));
}

#[test]
fn resource_dependent_activities_use_the_resource_calendar() {
    use v6_core::{Assignment, Resource, ResourceKind};
    let mut s = project();
    let mut four_day = Calendar::standard(7);
    four_day.name = "Mon–Thu".into();
    four_day.work_week[4] = false; // no Fridays
    s.calendars = vec![Calendar::standard(1), four_day];
    s.project.default_calendar = Some(1);
    s.resources.push(Resource {
        id: 1,
        code: "CREW".into(),
        name: "Crew".into(),
        kind: ResourceKind::Labor,
        max_units_per_day: Some(1.0),
        calendar: Some(7),
    });
    let mut a = act(1, 5);
    a.kind = ActivityKind::ResourceDependent;
    let b = act(2, 5); // task dependent: keeps the project calendar
    s.activities.extend([a, b]);
    for id in [1, 2] {
        s.assignments.push(Assignment {
            activity: id,
            resource: 1,
            units_per_day: 1.0,
        });
    }
    let r = schedule(&s).unwrap();
    // Mon 5 – Thu 8, then Mon 12.
    assert_eq!(r.activities[&1].finish, d("2026-01-12"));
    assert_eq!(r.activities[&2].finish, d("2026-01-09"));
    let u = level::usage(&s, &r);
    let crew = &u[&1];
    assert_eq!(crew.get(&d("2026-01-09")), Some(&1.0)); // only B on Friday
    assert_eq!(crew.get(&d("2026-01-12")), Some(&1.0)); // only A on Monday
    assert_eq!(crew.get(&d("2026-01-05")), Some(&2.0));
    // Leveling keeps A on the crew's days.
    let (l, _) = level::level(&s, &s.level).unwrap();
    for id in [1, 2] {
        let x = &l.activities[&id];
        assert!(x.start >= d("2026-01-05"));
    }
    let a = &l.activities[&1];
    let cal = &s.calendars[1];
    assert!(cal.is_work_day(a.start) && cal.is_work_day(a.finish));
}

#[test]
fn leveling_shares_a_resource_by_the_hour() {
    use v6_core::{Assignment, Resource, ResourceKind};
    // Two half-day jobs for one electrician fit in one day, one after the
    // other; a third waits for the next morning.
    let mut s = project();
    s.resources.push(Resource {
        id: 1,
        code: "EL".into(),
        name: "Electrician".into(),
        kind: ResourceKind::Labor,
        max_units_per_day: Some(1.0),
        calendar: None,
    });
    for id in 1..=3 {
        s.activities.push(act(id, 1));
        s.hours.durations.insert(id, (4.0, 4.0));
        s.assignments.push(Assignment {
            activity: id,
            resource: 1,
            units_per_day: 1.0,
        });
    }
    let (r, rep) = level::level(&s, &s.level).unwrap();
    let day = |id: u64| (r.activities[&id].start, r.activities[&id].finish);
    assert_eq!(day(1), (d("2026-01-05"), d("2026-01-05")));
    assert_eq!(day(2), (d("2026-01-05"), d("2026-01-05")));
    assert_eq!(day(3), (d("2026-01-06"), d("2026-01-06")));
    assert!(rep.unresolved.is_empty());
    // The histogram counts each half day once: one unit on Monday.
    let u = level::usage(&s, &r);
    assert_eq!(u[&1][&d("2026-01-05")], 1.0);
    assert!(level::overloads(&s, &u).is_empty());
    // Without resources to share, leveling changes nothing.
    let mut free = s.clone();
    free.resources[0].max_units_per_day = None;
    let (l, _) = level::level(&free, &free.level).unwrap();
    let plain = schedule(&free).unwrap();
    for id in 1..=3 {
        assert_eq!(l.activities[&id], plain.activities[&id]);
    }
}

#[test]
fn dates_from_other_projects_hold_activities() {
    // A (3 days) → B (2 days). A predecessor in another project lets A
    // start no earlier than Wednesday; a successor there needs B finished
    // by the following Monday.
    let mut s = project();
    s.activities.push(act(1, 3));
    s.activities.push(act(2, 2));
    s.relationships.push(fs(1, 2));
    s.external.insert(
        1,
        v6_core::ExternalDates {
            early_start: Some(d("2026-01-07")),
            late_finish: None,
        },
    );
    s.external.insert(
        2,
        v6_core::ExternalDates {
            early_start: None,
            late_finish: Some(d("2026-01-12")),
        },
    );
    let r = schedule(&s).unwrap();
    // A: Wed–Fri; B: Mon–Tue, a day past the other project's need.
    assert_eq!(r.activities[&1].start, d("2026-01-07"));
    assert_eq!(r.activities[&2].finish, d("2026-01-13"));
    assert_eq!(r.activities[&2].late_finish_date, d("2026-01-12"));
    assert_eq!(r.activities[&2].total_float, Some(-1));
    assert_eq!(r.activities[&1].total_float, Some(-1));
    // Whole-day scheduling gives the same.
    s.project.data_date = d("1800-01-06");
    s.external.get_mut(&1).unwrap().early_start = Some(d("1800-01-08"));
    s.external.get_mut(&2).unwrap().late_finish = Some(d("1800-01-13"));
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].start, d("1800-01-08"));
    assert_eq!(r.activities[&2].total_float, Some(-1));

    // Ignoring other projects drops both limits.
    s.options.ignore_external = true;
    let r = schedule(&s).unwrap();
    assert_eq!(r.activities[&1].start, d("1800-01-06"));
    assert_eq!(r.activities[&2].total_float, Some(0));
}
