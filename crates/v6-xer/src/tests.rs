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
