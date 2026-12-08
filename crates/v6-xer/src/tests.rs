use super::*;
use chrono::NaiveDate;
use v6_core::{Activity, ActivityKind, Calendar, Project, RelType, Relationship, Schedule, Wbs};

fn d(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn sample() -> Schedule {
    let mut cal = Calendar::standard(10);
    cal.exceptions.insert(d("2026-01-26"), false);
    let mut s = Schedule::new(Project {
        id: 5,
        code: "P1".into(),
        name: "Pilot".into(),
        data_date: d("2026-01-05"),
        default_calendar: Some(10),
        must_finish_by: None,
    });
    s.calendars = vec![cal];
    s.wbs.push(Wbs {
        id: 100,
        parent: None,
        code: "P1".into(),
        name: "Pilot".into(),
        seq: 0,
    });
    s.wbs.push(Wbs {
        id: 101,
        parent: Some(100),
        code: "CIV".into(),
        name: "Civil works".into(),
        seq: 1,
    });
    let mut m = Activity::new(1, "M1000", "Start", 0);
    m.kind = ActivityKind::StartMilestone;
    let mut a = Activity::new(2, "A1000", "Excavation — zone 1", 4);
    a.wbs = Some(101);
    let mut b = Activity::new(3, "A1010", "Footings", 3);
    b.wbs = Some(101);
    s.activities.extend([m, a, b]);
    s.relationships.push(Relationship {
        predecessor: 1,
        successor: 2,
        kind: RelType::FinishToStart,
        lag_days: 0,
    });
    s.relationships.push(Relationship {
        predecessor: 2,
        successor: 3,
        kind: RelType::StartToStart,
        lag_days: 2,
    });
    s
}

#[test]
fn round_trip_through_xer() {
    let s = sample();
    let r = v6_cpm::schedule(&s).unwrap();
    let bytes = new_xer(&s, Some(&r)).to_bytes();
    let x = XerFile::parse(&bytes).unwrap();
    let back = load_schedule(&x).unwrap();

    assert_eq!(back.project.data_date, d("2026-01-05"));
    assert_eq!(back.project.name, "Pilot");
    assert_eq!(back.activities.len(), 3);
    assert_eq!(back.relationships, s.relationships);
    assert_eq!(back.wbs.len(), 2);
    let a = back.activity(2).unwrap();
    assert_eq!(a.name, "Excavation — zone 1");
    assert_eq!(a.duration_days, 4);
    assert_eq!(back.activity(1).unwrap().kind, ActivityKind::StartMilestone);
    let cal = &back.calendars[0];
    assert_eq!(cal.work_week, [true, true, true, true, true, false, false]);
    assert_eq!(cal.exceptions.get(&d("2026-01-26")), Some(&false));

    // The dates V6 wrote come back as reference dates and match exactly.
    let r2 = v6_cpm::schedule(&back).unwrap();
    let c = v6_cpm::compare::compare(&back, &r2);
    assert_eq!(c.compared, 3);
    assert_eq!(c.matched, 3, "{:?}", c.mismatches);
}

#[test]
fn update_keeps_unknown_tables_and_fields() {
    let s = sample();
    let mut x = new_xer(&s, None);
    x.tables.push(Table {
        name: "RSRC".into(),
        fields: vec!["rsrc_id".into()],
        rows: vec![vec!["9".into()]],
    });
    x.table_mut("TASK").unwrap().fields.push("user_note".into());
    for row in &mut x.table_mut("TASK").unwrap().rows {
        row.push("keep me".into());
    }
    let r = v6_cpm::schedule(&s).unwrap();
    update_xer(&mut x, &s, &r);
    let y = XerFile::parse(&x.to_bytes()).unwrap();
    assert!(y.table("RSRC").is_some());
    let t = y.table("TASK").unwrap();
    assert!(
        t.rows
            .iter()
            .all(|row| t.get(row, "user_note") == Some("keep me"))
    );
    assert!(
        t.rows
            .iter()
            .all(|row| t.get(row, "early_start_date").is_some())
    );
}

#[test]
fn reads_clndr_data_with_line_breaks() {
    let data = "(0||CalendarData()(\r\n  (0||DaysOfWeek()(\r\n    (0||1()())\r\n    (0||2()(\r\n      (0||0(s|07:00|f|15:00)())))\r\n    (0||3()((0||0(s|07:00|f|15:00)())))\r\n    (0||4()((0||0(s|07:00|f|15:00)())))\r\n    (0||5()((0||0(s|07:00|f|15:00)())))\r\n    (0||6()((0||0(s|07:00|f|15:00)())))\r\n    (0||7()((0||0(s|07:00|f|12:00)())))))\r\n  (0||Exceptions()(\r\n    (0||0(d|46023)())))))";
    let mut c = Calendar::standard(1);
    assert!(calendar::apply_clndr_data(&mut c, data));
    // Six-day week: Monday–Saturday.
    assert_eq!(c.work_week, [true, true, true, true, true, true, false]);
    assert_eq!(c.exceptions.get(&d("2026-01-01")), Some(&false));
}

#[test]
fn latin1_bytes_round_trip() {
    let mut bytes =
        b"ERMHDR\t19.12\n%T\tPROJECT\n%F\tproj_id\tproj_short_name\n%R\t1\tCaf".to_vec();
    bytes.push(0xE9); // é in Windows-1252 / Latin-1
    bytes.extend_from_slice(b"\n%E\n");
    let x = XerFile::parse(&bytes).unwrap();
    assert_eq!(x.encoding, Encoding::Latin1);
    let t = x.table("PROJECT").unwrap();
    assert_eq!(t.get(&t.rows[0], "proj_short_name"), Some("Café"));
    assert_eq!(x.to_bytes(), bytes);
}

#[test]
fn rejects_non_xer() {
    assert!(matches!(XerFile::parse(b"hello"), Err(XerError::NotXer)));
}

#[test]
fn resources_round_trip() {
    use v6_core::{Assignment, Resource, ResourceKind};
    let mut s = sample();
    s.resources.push(Resource {
        id: 50,
        code: "CARP".into(),
        name: "Carpenters".into(),
        kind: ResourceKind::Labor,
        max_units_per_day: Some(4.0),
        calendar: Some(s.calendars[0].id),
    });
    s.resources.push(Resource {
        id: 51,
        code: "CONC".into(),
        name: "Concrete".into(),
        kind: ResourceKind::Material,
        max_units_per_day: None,
        calendar: None,
    });
    s.assignments.push(Assignment {
        activity: 2,
        resource: 50,
        units_per_day: 2.5,
    });
    s.assignments.push(Assignment {
        activity: 3,
        resource: 51,
        units_per_day: 10.0,
    });
    let x = XerFile::parse(&new_xer(&s, None).to_bytes()).unwrap();
    let back = load_schedule(&x).unwrap();
    assert_eq!(back.resources, s.resources);
    assert_eq!(back.assignments, s.assignments);
}

#[test]
fn reads_p6_style_resource_tables() {
    let xer = "ERMHDR\t19.12\n\
%T\tPROJECT\n%F\tproj_id\tproj_short_name\tlast_recalc_date\n%R\t1\tP\t2026-03-02 08:00\n\
%T\tTASK\n%F\ttask_id\tproj_id\ttask_code\ttask_name\ttarget_drtn_hr_cnt\n%R\t10\t1\tA1\tWork\t40\n\
%T\tRSRC\n%F\trsrc_id\trsrc_short_name\trsrc_name\trsrc_type\n%R\t7\tELEC\tElectricians\tRT_Labor\n%R\t8\tCRN\tCrane\tRT_Equip\n\
%T\tRSRCRATE\n%F\trsrc_rate_id\trsrc_id\tmax_qty_per_hr\tstart_date\n%R\t1\t7\t3\t2025-01-01 00:00\n%R\t2\t7\t5\t2026-01-01 00:00\n%R\t3\t7\t9\t2027-01-01 00:00\n\
%T\tTASKRSRC\n%F\ttaskrsrc_id\ttask_id\trsrc_id\ttarget_qty_per_hr\tremain_qty_per_hr\ttarget_qty\n%R\t1\t10\t7\t2\t2\t80\n%R\t2\t10\t8\t\t\t20\n%E\n";
    let s = load_schedule(&XerFile::parse(xer.as_bytes()).unwrap()).unwrap();
    let elec = s.resource(7).unwrap();
    assert_eq!(elec.max_units_per_day, Some(5.0)); // the rate in force on the data date
    assert_eq!(s.resource(8).unwrap().kind, v6_core::ResourceKind::Nonlabor);
    assert_eq!(s.resource(8).unwrap().max_units_per_day, None);
    assert_eq!(s.assignments[0].units_per_day, 2.0);
    // No rate: 20 units over 5 days of 8 hours.
    assert!((s.assignments[1].units_per_day - 0.5).abs() < 1e-9);
}

#[test]
fn schedule_options_round_trip() {
    use v6_core::{CriticalBy, FloatKind, LagCalendar, ProgressLogic};
    let mut s = sample();
    s.project.must_finish_by = Some(d("2026-03-31"));
    s.options.progress = ProgressLogic::ProgressOverride;
    s.options.float = FloatKind::Smallest;
    s.options.critical = CriticalBy::TotalFloat(2.0);
    s.options.lag_calendar = LagCalendar::Successor;
    s.options.open_ended_critical = true;
    s.options.use_expected_finish = false;
    s.options.ss_lag_from_early_start = false;
    s.options.float_paths = v6_core::FloatPaths {
        enabled: true,
        by_total_float: false,
        max_paths: 4,
        end: Some(s.activities[1].id),
    };
    s.activities[1].expected_finish = Some(d("2026-01-09"));
    s.activities[2].suspend = Some(d("2026-01-12"));
    s.activities[2].resume = Some(d("2026-01-19"));
    let back = load_schedule(&XerFile::parse(&new_xer(&s, None).to_bytes()).unwrap()).unwrap();
    assert_eq!(back.options, s.options);
    assert_eq!(back.project.must_finish_by, Some(d("2026-03-31")));
    assert_eq!(
        back.activity(2).unwrap().expected_finish,
        Some(d("2026-01-09"))
    );
    assert_eq!(back.activity(3).unwrap().resume, Some(d("2026-01-19")));

    s.options.critical = CriticalBy::LongestPath;
    s.options.float_paths.max_paths = 0;
    s.options.float_paths.end = None;
    let back = load_schedule(&XerFile::parse(&new_xer(&s, None).to_bytes()).unwrap()).unwrap();
    assert_eq!(back.options.critical, CriticalBy::LongestPath);
    assert_eq!(back.options.float_paths, s.options.float_paths);

    // Float paths are written to TASK when enabled.
    let r = v6_cpm::schedule(&s).unwrap();
    let mut x = new_xer(&s, None);
    update_xer(&mut x, &s, &r);
    let tt = x.table("TASK").unwrap();
    let paths = v6_cpm::paths::float_paths(&s, &r);
    assert!(!paths.is_empty());
    for row in &tt.rows {
        let id: u64 = tt.get(row, "task_id").unwrap().parse().unwrap();
        let want = paths.get(&id).map(|p| (p.0.to_string(), p.1.to_string()));
        let got = tt.get(row, "float_path").map(|p| {
            (
                p.to_string(),
                tt.get(row, "float_path_order").unwrap().to_string(),
            )
        });
        assert_eq!(got, want);
    }
}

#[test]
fn reads_p6_style_schedule_options_and_keeps_unchanged_codes() {
    use v6_core::{CriticalBy, LagCalendar, ProgressLogic};
    let xer = "ERMHDR\t19.12\n\
%T\tPROJECT\n%F\tproj_id\tproj_short_name\tlast_recalc_date\tcritical_drtn_hr_cnt\tcritical_path_type\n%R\t1\tP\t2026-03-02 08:00\t16\tCT_TotFloat\n\
%T\tSCHEDOPTIONS\n%F\tschedoptions_id\tproj_id\tsched_retained_logic\tsched_progress_override\tsched_calendar_on_relationship_lag\tsched_float_type\tsched_open_critical_flag\n%R\t9\t1\tN\tY\trcal_24Hour\tSomeOtherSpelling\tN\n\
%T\tTASK\n%F\ttask_id\tproj_id\ttask_code\ttask_name\ttarget_drtn_hr_cnt\n%R\t10\t1\tA1\tWork\t40\n%E\n";
    let mut x = XerFile::parse(xer.as_bytes()).unwrap();
    let s = load_schedule(&x).unwrap();
    assert_eq!(s.options.progress, ProgressLogic::ProgressOverride);
    assert_eq!(s.options.lag_calendar, LagCalendar::TwentyFourHour);
    assert_eq!(s.options.critical, CriticalBy::TotalFloat(2.0));
    let r = v6_cpm::schedule(&s).unwrap();
    update_xer(&mut x, &s, &r);
    let st = x.table("SCHEDOPTIONS").unwrap();
    // Untouched options keep the file's own spelling.
    assert_eq!(
        st.get(&st.rows[0], "sched_float_type"),
        Some("SomeOtherSpelling")
    );
    assert_eq!(
        st.get(&st.rows[0], "sched_calendar_on_relationship_lag"),
        Some("rcal_24Hour")
    );
}

#[test]
fn leveling_settings_from_p6_and_back() {
    use v6_core::LevelKey;
    // Field layout and codes as in a P6 export.
    let xer = "ERMHDR\t20.12\n\
%T\tPROJECT\n%F\tproj_id\tproj_short_name\tlast_recalc_date\n%R\t1\tP\t2026-03-02 08:00\n\
%T\tSCHEDOPTIONS\n%F\tschedoptions_id\tproj_id\tlevel_float_thrs_cnt\tlevel_over_alloc_pct\tlevel_within_float_flag\tlevel_all_rsrc_flag\tLevelPriorityList\n%R\t8\t1\t16\t25\tN\tN\tearly_start_date,/ASC\u{7f}\u{7f}\n\
%T\tRSRCLEVELLIST\n%F\trsrc_level_list_id\tschedoptions_id\trsrc_id\n%R\t1\t8\t7\n%R\t2\t99\t8\n\
%T\tTASK\n%F\ttask_id\tproj_id\ttask_code\ttask_name\ttarget_drtn_hr_cnt\n%R\t10\t1\tA1\tWork\t40\n%E\n";
    let mut x = XerFile::parse(xer.as_bytes()).unwrap();
    let mut s = load_schedule(&x).unwrap();
    assert_eq!(s.level.resources, Some(vec![7]));
    assert_eq!(s.level.priority, vec![(LevelKey::EarlyStart, false)]);
    assert_eq!(s.level.preserve_min_float, 2);
    assert_eq!(s.level.max_overallocation_pct, 25.0);
    assert!(!s.level.within_float);

    // Unchanged settings keep the file's own text.
    let r = v6_cpm::schedule(&s).unwrap();
    update_xer(&mut x, &s, &r);
    let st = x.table("SCHEDOPTIONS").unwrap();
    assert_eq!(
        st.get(&st.rows[0], "LevelPriorityList"),
        Some("early_start_date,/ASC\u{7f}\u{7f}")
    );

    // Changes are written, and other projects' lists are kept.
    s.level.resources = Some(vec![7, 8]);
    s.level.priority = vec![(LevelKey::TotalFloat, true), (LevelKey::EarlyStart, false)];
    update_xer(&mut x, &s, &r);
    let back = load_schedule(&XerFile::parse(&x.to_bytes()).unwrap()).unwrap();
    let mut res = back.level.resources.unwrap();
    res.sort_unstable();
    assert_eq!(res, vec![7, 8]);
    assert_eq!(back.level.priority, s.level.priority);
    let t = x.table("RSRCLEVELLIST").unwrap();
    assert!(
        t.rows
            .iter()
            .any(|r| t.get(r, "schedoptions_id") == Some("99"))
    );

    s.level.resources = None;
    update_xer(&mut x, &s, &r);
    let st = x.table("SCHEDOPTIONS").unwrap();
    assert_eq!(st.get(&st.rows[0], "level_all_rsrc_flag"), Some("Y"));
}

#[test]
fn added_and_deleted_activities_and_links_reach_the_xer() {
    // Two projects; project 1 has A1 -> A2 -> A3, project 2 has B1.
    let xer = "ERMHDR\t20.12\n\
%T\tPROJECT\n%F\tproj_id\tproj_short_name\tlast_recalc_date\n%R\t1\tP\t2026-03-02 08:00\n%R\t2\tQ\t2026-03-02 08:00\n\
%T\tTASK\n%F\ttask_id\tproj_id\ttask_code\ttask_name\ttarget_drtn_hr_cnt\tremain_drtn_hr_cnt\tduration_type\tguid\n\
%R\t10\t1\tA1\tOne\t12\t12\tDT_FixedDrtn\tg1\n%R\t11\t1\tA2\tTwo\t40\t40\tDT_FixedDrtn\tg2\n%R\t12\t1\tA3\tThree\t8\t8\tDT_FixedDrtn\tg3\n%R\t20\t2\tB1\tOther\t8\t8\tDT_FixedDrtn\tg4\n\
%T\tTASKPRED\n%F\ttask_pred_id\ttask_id\tpred_task_id\tproj_id\tpred_proj_id\tpred_type\tlag_hr_cnt\n\
%R\t1\t11\t10\t1\t1\tPR_FS\t0\n%R\t2\t12\t11\t1\t1\tPR_FS\t0\n%R\t3\t20\t12\t2\t1\tPR_FS\t0\n\
%T\tTASKRSRC\n%F\ttaskrsrc_id\ttask_id\tproj_id\trsrc_id\n%R\t1\t11\t1\t7\n%R\t2\t10\t1\t7\n%E\n";
    let mut x = XerFile::parse(xer.as_bytes()).unwrap();
    assert_eq!(
        project_list(&x),
        vec![(1, "P".into(), 3), (2, "Q".into(), 1)]
    );
    let mut s = load_project(&x, 1).unwrap();
    // Delete A2, link A1 -> A3 SS+1, add A4 after A3.
    s.activities.retain(|a| a.code != "A2");
    s.relationships
        .retain(|r| r.predecessor != 11 && r.successor != 11);
    s.relationships.push(Relationship {
        predecessor: 10,
        successor: 12,
        kind: RelType::StartToStart,
        lag_days: 1,
    });
    let new_id = next_id(&x, "TASK", "task_id");
    assert_eq!(new_id, 21);
    s.activities.push(Activity::new(new_id, "A4", "Four", 2));
    s.relationships.push(Relationship {
        predecessor: 12,
        successor: new_id,
        kind: RelType::FinishToStart,
        lag_days: 0,
    });
    let r = v6_cpm::schedule(&s).unwrap();
    update_xer(&mut x, &s, &r);

    let tt = x.table("TASK").unwrap();
    let codes: Vec<_> = tt
        .rows
        .iter()
        .map(|r| tt.get(r, "task_code").unwrap())
        .collect();
    assert_eq!(codes, vec!["A1", "A3", "B1", "A4"]);
    let a4 = tt.rows.last().unwrap();
    assert_eq!(tt.get(a4, "duration_type"), Some("DT_FixedDrtn"));
    assert_eq!(tt.get(a4, "guid"), None);
    assert_eq!(tt.get(a4, "target_drtn_hr_cnt"), Some("16"));
    // A1's part-day duration is kept as P6 wrote it.
    assert_eq!(tt.get(&tt.rows[0], "target_drtn_hr_cnt"), Some("12"));
    let tr = x.table("TASKRSRC").unwrap();
    assert_eq!(tr.rows.len(), 1);

    let back = load_project(&XerFile::parse(&x.to_bytes()).unwrap(), 1).unwrap();
    let mut links: Vec<_> = back
        .relationships
        .iter()
        .map(|r| (r.predecessor, r.successor, r.kind, r.lag_days))
        .collect();
    links.sort_by_key(|l| (l.0, l.1));
    assert_eq!(
        links,
        vec![
            (10, 12, RelType::StartToStart, 1),
            (12, 21, RelType::FinishToStart, 0)
        ]
    );
    // The link into the other project is kept.
    let pt = x.table("TASKPRED").unwrap();
    assert!(pt.rows.iter().any(|r| pt.get(r, "task_id") == Some("20")));
    assert_eq!(pt.rows.len(), 3);
}

/// Damaged or unusual files must never crash V6: every stage either works or
/// returns an error.
#[test]
fn corrupted_files_never_panic() {
    let original = include_bytes!("../../../samples/v6-demo-office-fitout.xer");
    let text = String::from_utf8_lossy(original).into_owned();
    let lines: Vec<&str> = text.split("\r\n").collect();
    let mut seed = 99u64;
    let mut rnd = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n.max(1)
    };
    let junk = [
        "",
        "-1",
        "0",
        "abc",
        "1e308",
        "-1e308",
        "NaN",
        "inf",
        "99999999999999999999",
        "2026-13-45 99:99",
        "0000-00-00 00:00",
        "TT_Bogus",
        "PR_XX",
        "\u{7f}\u{7f}",
        "9e15",
        "-40",
        "2026-02-30 08:00",
    ];
    // V6_FUZZ_ROUNDS raises the count for a longer run.
    let rounds: usize = std::env::var("V6_FUZZ_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400);
    for round in 0..rounds {
        let mut ls: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        match round % 4 {
            // Cut the file short.
            0 => ls.truncate(rnd(ls.len())),
            // Drop some lines (including table and field headers).
            1 => {
                for _ in 0..1 + rnd(6) {
                    if !ls.is_empty() {
                        let i = rnd(ls.len());
                        ls.remove(i);
                    }
                }
            }
            // Replace values with junk.
            _ => {
                for _ in 0..1 + rnd(30) {
                    let i = rnd(ls.len());
                    if !ls[i].starts_with("%R") {
                        continue;
                    }
                    let mut cells: Vec<String> = ls[i].split('\t').map(String::from).collect();
                    let c = 1 + rnd(cells.len().saturating_sub(1));
                    if c < cells.len() {
                        cells[c] = junk[rnd(junk.len())].to_string();
                    }
                    ls[i] = cells.join("\t");
                }
            }
        }
        let bytes = ls.join("\r\n").into_bytes();
        let Ok(x) = XerFile::parse(&bytes) else {
            continue;
        };
        let _ = x.to_bytes();
        for (pid, ..) in project_list(&x) {
            let Ok(s) = load_project(&x, pid) else {
                continue;
            };
            let mut y = x.clone();
            update_xer_structure(&mut y, &s);
            let Ok(r) = v6_cpm::schedule(&s) else {
                continue;
            };
            let _ = v6_cpm::compare::compare(&s, &r);
            let _ = v6_cpm::check::check_schedule(&s, &r, Default::default());
            let usage = v6_cpm::level::usage(&s, &r);
            let _ = v6_cpm::level::overloads(&s, &usage);
            let _ = v6_cpm::level::level(&s, &s.level);
            update_xer(&mut y, &s, &r);
            let _ = new_xer(&s, Some(&r)).to_bytes();
        }
    }
}

#[test]
fn edited_constraints_reach_the_xer() {
    use v6_core::{Constraint, ConstraintKind};
    let xer = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/v6-demo-office-fitout.xer"
    ))
    .unwrap();
    let x = XerFile::parse(&xer).unwrap();
    let mut s = load_schedule(&x).unwrap();
    let d = chrono::NaiveDate::from_ymd_opt(2026, 3, 2).unwrap();
    s.activities[3].constraints = vec![
        Constraint {
            kind: ConstraintKind::StartOnOrAfter,
            date: Some(d),
        },
        Constraint {
            kind: ConstraintKind::FinishOnOrBefore,
            date: Some(d + chrono::Duration::days(20)),
        },
    ];
    s.activities[4].constraints = vec![Constraint {
        kind: ConstraintKind::AsLateAsPossible,
        date: None,
    }];
    s.activities[5].constraints.clear();
    let mut y = x.clone();
    update_xer_structure(&mut y, &s);
    let back = load_schedule(&XerFile::parse(&y.to_bytes()).unwrap()).unwrap();
    for i in 3..=5 {
        assert_eq!(back.activities[i].constraints, s.activities[i].constraints);
    }
    // Unchanged activities keep P6's exact text.
    let t = |f: &XerFile| f.table("TASK").unwrap().rows[0].clone();
    assert_eq!(t(&x), t(&y));
}

#[test]
fn edited_calendars_reach_the_xer() {
    let xer = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/v6-demo-office-fitout.xer"
    ))
    .unwrap();
    let x = XerFile::parse(&xer).unwrap();
    let mut s = load_schedule(&x).unwrap();
    // Unedited: the CALENDAR table is untouched.
    let mut y = x.clone();
    update_xer_structure(&mut y, &s);
    assert_eq!(
        x.table("CALENDAR").unwrap().rows,
        y.table("CALENDAR").unwrap().rows
    );
    let c = &mut s.calendars[0];
    c.work_week[5] = true; // Saturdays
    c.hours_per_day = 10.0;
    c.work_times = None; // as the Calendars window does on such edits
    c.name = "Six-day".into();
    let hol = NaiveDate::from_ymd_opt(2026, 2, 16).unwrap();
    c.exceptions.insert(hol, false);
    let want = c.clone();
    let a = s.activities[1].id;
    let other = s.calendars.get(1).map(|c| c.id);
    if let Some(o) = other {
        s.activities[1].calendar = Some(o);
    }
    update_xer_structure(&mut y, &s);
    let back = load_schedule(&XerFile::parse(&y.to_bytes()).unwrap()).unwrap();
    let got = back.calendars.iter().find(|c| c.id == want.id).unwrap();
    assert_eq!(got, &want);
    assert_eq!(
        back.activity(a).unwrap().calendar,
        s.activity(a).unwrap().calendar
    );
}

#[test]
fn p6_xml_import() {
    use v6_core::{ConstraintKind, Status};
    let bytes = include_bytes!("../tests/data/two-projects.xml");
    assert!(crate::is_p6_xml(bytes));
    assert!(!crate::is_p6_xml(b"ERMHDR\t20.12\n"));
    let x = crate::read_schedule_file(bytes).unwrap();
    let list = project_list(&x);
    assert_eq!(list, vec![(1, "FITOUT".into(), 3), (2, "OTHER".into(), 1)]);

    let s = load_project(&x, 1).unwrap();
    assert_eq!(s.project.name, "Office fit-out");
    assert_eq!(
        s.project.data_date,
        NaiveDate::from_ymd_opt(2026, 3, 2).unwrap()
    );
    let cal = &s.calendars[0];
    assert_eq!(cal.work_week, [true, true, true, true, true, false, false]);
    assert_eq!(
        cal.exceptions
            .get(&NaiveDate::from_ymd_opt(2026, 3, 4).unwrap()),
        Some(&false)
    );
    assert_eq!(
        cal.exceptions
            .get(&NaiveDate::from_ymd_opt(2026, 3, 7).unwrap()),
        Some(&true)
    );
    // WBS: project node, two children, one grandchild.
    assert_eq!(s.wbs.len(), 4);
    let a = s.activity(100).unwrap();
    assert_eq!(
        (a.code.as_str(), a.status, a.duration_days),
        ("A1000", Status::Completed, 2)
    );
    let b = s.activity(101).unwrap();
    assert_eq!(b.duration_days, 5);
    assert_eq!(b.constraints[0].kind, ConstraintKind::StartOnOrAfter);
    assert_eq!(b.codes.get(&70), Some(&72));
    assert!(b.reference.is_some());
    assert_eq!(s.activity(102).unwrap().kind, ActivityKind::FinishMilestone);
    assert_eq!(s.relationships.len(), 2);
    assert_eq!(s.external_links.len(), 1);
    assert_eq!(
        (
            s.external_links[0].other_project.as_str(),
            s.external_links[0].other_code.as_str()
        ),
        ("OTHER", "B1")
    );
    assert_eq!(s.relationships[1].kind, RelType::FinishToFinish);
    assert_eq!(s.relationships[1].lag_days, 2);
    assert_eq!(s.resources[0].name, "Carpenters & joiners");
    assert_eq!(s.resources[0].max_units_per_day, Some(2.0));
    assert_eq!(s.assignments[0].units_per_day, 1.5);
    assert_eq!(s.code_values.len(), 2);

    // Schedule options, leveling settings and the leveled resources.
    {
        use v6_core::{CriticalBy, FloatKind, LagCalendar, LevelKey, ProgressLogic};
        let o = load_project(&x, 2).unwrap();
        assert_eq!(o.options.progress, ProgressLogic::ProgressOverride);
        assert_eq!(o.options.float, FloatKind::Smallest);
        assert_eq!(o.options.lag_calendar, LagCalendar::TwentyFourHour);
        assert_eq!(o.options.critical, CriticalBy::TotalFloat(2.0));
        assert!(o.options.open_ended_critical);
        assert!(!o.options.use_expected_finish);
        assert!(!o.options.ss_lag_from_early_start);
        let fp = o.options.float_paths;
        assert!(fp.enabled && !fp.by_total_float);
        assert_eq!((fp.max_paths, fp.end), (4, Some(200)));
        assert!(o.level.within_float);
        assert_eq!(o.level.preserve_min_float, 1);
        assert_eq!(o.level.max_overallocation_pct, 25.0);
        assert_eq!(o.level.resources, Some(vec![900]));
        assert_eq!(
            o.level.priority,
            vec![(LevelKey::TotalFloat, true), (LevelKey::ActivityId, false)]
        );
        // The top-level link from project 1's handover to project 2.
        assert_eq!(o.external_links.len(), 1);
        assert_eq!(o.external_links[0].other_code, "M9000");
        assert!(o.external_links[0].from_other);
        // Project 1 gives no options: P6's defaults.
        assert_eq!(s.options.progress, ProgressLogic::RetainedLogic);
        assert_eq!(s.level.resources, None);
    }

    // It schedules, matches the dates P6 stored, and saves as XER.
    let r = v6_cpm::schedule(&s).unwrap();
    let c = v6_cpm::compare::compare(&s, &r);
    assert_eq!(c.mismatches.len(), 0, "{:?}", c.mismatches);
    let mut y = x.clone();
    update_xer(&mut y, &s, &r);
    let back = load_project(&XerFile::parse(&y.to_bytes()).unwrap(), 1).unwrap();
    assert_eq!(back.activities.len(), 3);
    assert_eq!(back.relationships, s.relationships);

    // Cut-off and damaged files never panic.
    for k in (0..bytes.len()).step_by(23) {
        if let Ok(x) = crate::read_schedule_file(&bytes[..k]) {
            for (pid, ..) in project_list(&x) {
                if let Ok(s) = load_project(&x, pid) {
                    let _ = v6_cpm::schedule(&s);
                }
            }
        }
        let mut junk = bytes.to_vec();
        junk[k] = b"<>&;/x#"[k % 7];
        let _ = crate::read_schedule_file(&junk);
    }
    // Broken XML is an error, not a crash.
    assert!(crate::read_schedule_file(b"<APIBusinessObjects><Project>").is_err());
    assert!(crate::read_schedule_file(b"<?xml version='1.0'?><APIBusinessObjects/>").is_err());
}

#[test]
fn part_day_durations_are_scheduled_in_hours() {
    // A is 1.5 days (12 h) from Monday; B (1 day) follows it.
    let xer = "ERMHDR\t20.12\n\
%T\tCALENDAR\n%F\tclndr_id\tclndr_name\tday_hr_cnt\n%R\t1\tStd\t8\n\
%T\tPROJECT\n%F\tproj_id\tproj_short_name\tlast_recalc_date\tclndr_id\n%R\t1\tP\t2026-03-02 08:00\t1\n\
%T\tTASK\n%F\ttask_id\tproj_id\tclndr_id\ttask_code\ttask_name\ttarget_drtn_hr_cnt\tremain_drtn_hr_cnt\n\
%R\t10\t1\t1\tA\tA\t12\t12\n%R\t11\t1\t1\tB\tB\t8\t8\n%R\t12\t1\t1\tC\tC\t40\t40\n\
%T\tTASKPRED\n%F\ttask_pred_id\ttask_id\tpred_task_id\tproj_id\tpred_proj_id\tpred_type\tlag_hr_cnt\n\
%R\t1\t11\t10\t1\t1\tPR_FS\t0\n%R\t2\t12\t10\t1\t1\tPR_SS\t4\n%E\n";
    let s = load_schedule(&XerFile::parse(xer.as_bytes()).unwrap()).unwrap();
    assert_eq!(
        s.activity(10).unwrap().duration_days,
        2,
        "rounded for display"
    );
    assert!(s.exact_duration_hours(s.activity(10).unwrap()).is_some());
    let r = v6_cpm::schedule(&s).unwrap();
    let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    let a = &r.activities[&10];
    assert_eq!((a.start, a.finish), (d(3, 2), d(3, 3)));
    // B starts Tuesday at noon, right after A, and ends Wednesday.
    let b = &r.activities[&11];
    assert_eq!((b.start, b.finish), (d(3, 3), d(3, 4)));
    // C starts half a day after A (SS + 4 h): Monday noon, 5 days → next Monday.
    let c = &r.activities[&12];
    assert_eq!((c.start, c.finish), (d(3, 2), d(3, 9)));
    // C ends Monday noon. B (ends Wednesday noon) can slip half of
    // Wednesday, Thursday, Friday and half of Monday: 3 days.
    assert_eq!(r.project_finish_date, d(3, 9));
    assert_eq!(b.total_float_exact, Some(3.0));
    assert_eq!(r.activities[&10].total_float_exact, Some(0.0));
    // Editing A's duration in days drops the exact hours.
    let mut s2 = s.clone();
    s2.activities[0].duration_days = 3;
    s2.activities[0].remaining_days = 3;
    assert!(s2.exact_duration_hours(&s2.activities[0]).is_none());
    let r2 = v6_cpm::schedule(&s2).unwrap();
    assert_eq!(r2.activities[&11].start, d(3, 5));
}

#[test]
fn typed_part_day_durations_are_saved_in_hours() {
    let xer = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../samples/v6-demo-office-fitout.xer"
    ))
    .unwrap();
    let mut x = XerFile::parse(&xer).unwrap();
    let mut s = load_schedule(&x).unwrap();
    // Saving without edits keeps every duration's text.
    let mut y = x.clone();
    update_xer_structure(&mut y, &s);
    assert_eq!(x.table("TASK").unwrap().rows, y.table("TASK").unwrap().rows);

    let i = s
        .activities
        .iter()
        .position(|a| a.status == v6_core::Status::NotStarted && a.duration_days > 2)
        .unwrap();
    let hpd = s.calendar_for(&s.activities[i]).hours_per_day;
    let (whole, exact) = v6_core::split_days(1.5, hpd);
    assert_eq!((whole, exact), (2, Some(1.5 * hpd)));
    let id = s.activities[i].id;
    s.activities[i].duration_days = whole;
    s.activities[i].remaining_days = whole;
    s.hours.durations.insert(id, (1.5 * hpd, 1.5 * hpd));
    update_xer_structure(&mut x, &s);
    let back = load_schedule(&XerFile::parse(&x.to_bytes()).unwrap()).unwrap();
    let a = back.activity(id).unwrap();
    assert_eq!(a.duration_days, 2);
    assert_eq!(back.exact_duration_hours(a), Some((1.5 * hpd, 1.5 * hpd)));
    // Back to whole days: the exact hours go.
    let (whole, exact) = v6_core::split_days(3.0, hpd);
    assert_eq!((whole, exact), (3, None));
}

#[test]
fn p6_work_times_set_each_days_hours() {
    // Mon–Thu 07:00–17:00 with an hour for lunch (9 h), Fridays off, and a
    // Saturday morning worked (08:00–12:00). Durations count 8 h days.
    let day = "(0||0(s|07:00|f|12:00)())(0||1(s|13:00|f|17:00)())";
    let data = format!(
        "(0||CalendarData()((0||DaysOfWeek()((0||1()())(0||2()({day}))(0||3()({day}))\
         (0||4()({day}))(0||5()({day}))(0||6()())(0||7()())))\
         (0||Exceptions()((0||0(d|46088)((0||0(s|08:00|f|12:00)())))))))"
    );
    let xer = format!(
        "ERMHDR\t20.12\n\
%T\tCALENDAR\n%F\tclndr_id\tclndr_name\tday_hr_cnt\tclndr_data\n%R\t1\tLong days\t8\t{data}\n\
%T\tPROJECT\n%F\tproj_id\tproj_short_name\tlast_recalc_date\tclndr_id\n%R\t1\tP\t2026-03-02 08:00\t1\n\
%T\tTASK\n%F\ttask_id\tproj_id\tclndr_id\ttask_code\ttask_name\ttarget_drtn_hr_cnt\tremain_drtn_hr_cnt\n\
%R\t10\t1\t1\tA\tA\t36\t36\n%R\t11\t1\t1\tB\tB\t40\t40\n%R\t12\t1\t1\tC\tC\t41\t41\n%E\n"
    );
    let x = XerFile::parse(xer.as_bytes()).unwrap();
    let s = load_schedule(&x).unwrap();
    let wt = s.calendars[0].work_times.as_ref().expect("work times read");
    assert_eq!(wt.week[0], (7.0, 9.0));
    assert_eq!(wt.week[4], (0.0, 0.0));
    let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    assert_eq!(wt.days.get(&d(3, 7)), Some(&(8.0, 4.0)));
    let r = v6_cpm::schedule(&s).unwrap();
    // 36 h is four long days: done on Thursday (not the next Monday).
    assert_eq!(r.activities[&10].finish, d(3, 5));
    // 40 h needs Saturday morning as well.
    assert_eq!(r.activities[&11].finish, d(3, 7));
    // 41 h runs into Monday.
    assert_eq!(r.activities[&12].finish, d(3, 9));

    // Unchanged calendars keep P6's data on save; new files keep the hours.
    let mut y = x.clone();
    update_xer_structure(&mut y, &s);
    assert_eq!(
        x.table("CALENDAR").unwrap().rows,
        y.table("CALENDAR").unwrap().rows
    );
    let back = load_schedule(&XerFile::parse(&new_xer(&s, None).to_bytes()).unwrap()).unwrap();
    assert_eq!(back.calendars[0].work_times, s.calendars[0].work_times);
}

#[test]
fn links_to_other_projects() {
    // MAIN: A (5 d) → B (2 d), and C (1 d). SUPPLY: X, Y, as P6 last
    // scheduled them. X → A is FS + 1 day, B → Y is FS, X → C is FS but C
    // has an external early start stored by P6, which wins.
    let xer = "ERMHDR\t20.12\n\
%T\tCALENDAR\n%F\tclndr_id\tclndr_name\tday_hr_cnt\n%R\t1\tStd\t8\n\
%T\tPROJECT\n%F\tproj_id\tproj_short_name\tlast_recalc_date\tclndr_id\n\
%R\t1\tMAIN\t2026-03-02 08:00\t1\n%R\t2\tSUPPLY\t2026-03-02 08:00\t1\n\
%T\tSCHEDOPTIONS\n%F\tschedoptions_id\tproj_id\tsched_outer_depend_type\n%R\t1\t1\tSD_Both\n\
%T\tTASK\n%F\ttask_id\tproj_id\tclndr_id\ttask_code\ttask_name\tstatus_code\ttarget_drtn_hr_cnt\tremain_drtn_hr_cnt\tearly_start_date\tearly_end_date\tlate_start_date\tlate_end_date\texternal_early_start_date\n\
%R\t10\t1\t1\tA\tFit-out\tTK_NotStart\t40\t40\t\t\t\t\t\n\
%R\t11\t1\t1\tB\tHandover\tTK_NotStart\t16\t16\t\t\t\t\t\n\
%R\t12\t1\t1\tC\tSigns\tTK_NotStart\t8\t8\t\t\t\t\t2026-03-10 08:00\n\
%R\t20\t2\t1\tX\tDeliver units\tTK_NotStart\t24\t24\t2026-03-02 08:00\t2026-03-04 16:00\t2026-03-02 08:00\t2026-03-04 16:00\t\n\
%R\t21\t2\t1\tY\tOccupy\tTK_NotStart\t8\t8\t2026-03-12 08:00\t2026-03-12 16:00\t2026-03-12 08:00\t2026-03-12 16:00\t\n\
%T\tTASKPRED\n%F\ttask_pred_id\ttask_id\tpred_task_id\tproj_id\tpred_proj_id\tpred_type\tlag_hr_cnt\n\
%R\t1\t11\t10\t1\t1\tPR_FS\t0\n%R\t2\t10\t20\t1\t2\tPR_FS\t8\n\
%R\t3\t21\t11\t2\t1\tPR_FS\t0\n%R\t4\t12\t20\t1\t2\tPR_FS\t0\n%E\n";
    let x = XerFile::parse(xer.as_bytes()).unwrap();
    let s = load_project(&x, 1).unwrap();
    assert_eq!(s.activities.len(), 3);
    assert_eq!(s.relationships.len(), 1, "only links inside MAIN");
    assert_eq!(s.external_links.len(), 3);
    let l = s.external_links.iter().find(|l| l.activity == 10).unwrap();
    assert_eq!(
        (
            l.other_project.as_str(),
            l.other_code.as_str(),
            l.from_other
        ),
        ("SUPPLY", "X", true)
    );
    assert_eq!((l.kind, l.lag_days), (RelType::FinishToStart, 1));
    let out = s.external_links.iter().find(|l| l.activity == 11).unwrap();
    assert_eq!((out.other_code.as_str(), out.from_other), ("Y", false));

    // X finishes Wednesday; a day's lag lets A start Friday. Y starts the
    // next Thursday, so B must finish by Wednesday.
    assert_eq!(s.external[&10].early_start, Some(d("2026-03-06")));
    assert_eq!(s.external[&11].late_finish, Some(d("2026-03-11")));
    assert_eq!(s.external[&12].early_start, Some(d("2026-03-10")));

    let r = v6_cpm::schedule(&s).unwrap();
    assert_eq!(r.activities[&10].start, d("2026-03-06"));
    // B: Fri 13th – Mon 16th, three days later than Y needs.
    assert_eq!(r.activities[&11].finish, d("2026-03-16"));
    assert_eq!(r.activities[&11].total_float, Some(-3));
    assert_eq!(r.activities[&12].start, d("2026-03-10"));

    // Saving keeps the links to SUPPLY and the option; ignoring other
    // projects is saved as P6 writes it.
    let mut y = x.clone();
    let mut s2 = s.clone();
    s2.options.ignore_external = true;
    update_xer(&mut y, &s2, &v6_cpm::schedule(&s2).unwrap());
    let y = XerFile::parse(&y.to_bytes()).unwrap();
    assert_eq!(y.table("TASKPRED").unwrap().rows.len(), 4);
    let st = y.table("SCHEDOPTIONS").unwrap();
    assert_eq!(
        st.get(&st.rows[0], "sched_outer_depend_type"),
        Some("SD_None")
    );
    let back = load_project(&y, 1).unwrap();
    assert!(back.options.ignore_external);
    assert_eq!(back.external_links.len(), 3);
    let r = v6_cpm::schedule(&back).unwrap();
    assert_eq!(r.activities[&10].start, d("2026-03-02"));
    assert_eq!(r.activities[&11].total_float, Some(0));
    // Deleting A drops its links, the one to SUPPLY included.
    let mut z = x.clone();
    let mut s3 = s.clone();
    s3.activities.retain(|a| a.id != 10);
    s3.relationships.clear();
    update_xer(&mut z, &s3, &v6_cpm::schedule(&s3).unwrap());
    assert_eq!(z.table("TASKPRED").unwrap().rows.len(), 2);
    // SUPPLY sees the same links from its side.
    let other = load_project(&x, 2).unwrap();
    assert_eq!(other.external_links.len(), 3);
}
