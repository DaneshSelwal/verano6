//! A built-in demo project so V6 can be tried without a P6 export.

use chrono::NaiveDate;
use v6_core::{
    Activity, ActivityKind, Calendar, Constraint, ConstraintKind, Project, RelType, Relationship,
    Schedule, Status, Wbs,
};

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).expect("valid sample date")
}

pub fn sample_schedule() -> Schedule {
    let mut office = Calendar::standard(1);
    office.name = "Office 5-day".into();
    office.exceptions.insert(d(2026, 1, 26), false);
    office.exceptions.insert(d(2026, 3, 4), false);
    let mut site = Calendar::standard(2);
    site.name = "Site 6-day".into();
    site.work_week = [true, true, true, true, true, true, false];
    site.exceptions.insert(d(2026, 1, 26), false);

    let mut s = Schedule::new(Project {
        id: 1,
        code: "V6-DEMO".into(),
        name: "V6 Demo — Office Fit-out".into(),
        data_date: d(2026, 1, 14),
        default_calendar: Some(1),
    });
    s.calendars = vec![office, site];

    let wbs = [
        (1, None, "DEMO", "V6 Demo — Office Fit-out"),
        (10, Some(1), "DES", "Design & approvals"),
        (11, Some(1), "PRC", "Procurement"),
        (12, Some(1), "SITE", "Site works"),
        (13, Some(1), "MEP", "Services (MEP)"),
        (14, Some(1), "FIN", "Finishes"),
        (15, Some(1), "HO", "Handover"),
    ];
    for (i, (id, parent, code, name)) in wbs.into_iter().enumerate() {
        s.wbs.push(Wbs {
            id,
            parent,
            code: code.into(),
            name: name.into(),
            seq: i as i64,
        });
    }

    // (id, code, name, days, wbs, calendar)
    let acts: [(u64, &str, &str, i64, u64, u64); 22] = [
        (1, "M1000", "Notice to proceed", 0, 10, 1),
        (2, "D1000", "Detailed design", 5, 10, 1),
        (3, "D1010", "Authority approvals", 8, 10, 1),
        (4, "P1000", "Order long-lead HVAC units", 15, 11, 1),
        (5, "P1010", "Procure partitions & ceilings", 10, 11, 1),
        (6, "P1020", "Procure electrical fittings", 8, 11, 1),
        (7, "S1000", "Site mobilisation", 2, 12, 2),
        (8, "S1010", "Strip-out existing finishes", 6, 12, 2),
        (9, "S1020", "Partition framing", 8, 12, 2),
        (10, "M2000", "HVAC first fix", 10, 13, 2),
        (11, "M2010", "Electrical first fix", 8, 13, 2),
        (12, "M2020", "Plumbing first fix", 5, 13, 2),
        (13, "S1030", "Close-up boarding", 6, 12, 2),
        (14, "F1000", "Ceiling grid & tiles", 7, 14, 2),
        (15, "F1010", "Painting", 8, 14, 2),
        (16, "F1020", "Flooring", 6, 14, 2),
        (17, "M2100", "HVAC commissioning", 4, 13, 1),
        (18, "M2110", "Electrical testing", 3, 13, 1),
        (19, "F1030", "Furniture installation", 5, 14, 2),
        (20, "H1000", "Snagging & rectification", 4, 15, 1),
        (21, "H1010", "Handover documentation", 3, 15, 1),
        (22, "M9000", "Practical completion", 0, 15, 1),
    ];
    for (id, code, name, days, w, cal) in acts {
        let mut a = Activity::new(id, code, name, days);
        a.wbs = Some(w);
        a.calendar = Some(cal);
        s.activities.push(a);
    }
    fn get(s: &mut Schedule, id: u64) -> &mut Activity {
        s.activities
            .iter_mut()
            .find(|a| a.id == id)
            .expect("sample activity")
    }

    let a = get(&mut s, 1);
    a.kind = ActivityKind::StartMilestone;
    a.status = Status::Completed;
    a.actual_start = Some(d(2026, 1, 5));
    a.actual_finish = Some(d(2026, 1, 5));
    let a = get(&mut s, 2);
    a.status = Status::Completed;
    a.actual_start = Some(d(2026, 1, 5));
    a.actual_finish = Some(d(2026, 1, 9));
    let a = get(&mut s, 3);
    a.status = Status::InProgress;
    a.actual_start = Some(d(2026, 1, 12));
    a.remaining_days = 6;
    let a = get(&mut s, 22);
    a.kind = ActivityKind::FinishMilestone;
    a.constraints.push(Constraint {
        kind: ConstraintKind::FinishOnOrBefore,
        date: Some(d(2026, 4, 30)),
    });

    use RelType::*;
    let rels: [(u64, u64, RelType, i64); 27] = [
        (1, 2, FinishToStart, 0),
        (2, 3, FinishToStart, 0),
        (2, 4, FinishToStart, 0),
        (3, 5, FinishToStart, 0),
        (3, 6, FinishToStart, 0),
        (3, 7, FinishToStart, 0),
        (7, 8, FinishToStart, 0),
        (8, 9, FinishToStart, 0),
        (5, 9, FinishToStart, 0),
        (4, 10, FinishToStart, 0),
        (9, 10, StartToStart, 3),
        (9, 11, StartToStart, 2),
        (6, 11, FinishToStart, 0),
        (9, 12, StartToStart, 4),
        (10, 13, FinishToStart, 0),
        (11, 13, FinishToStart, 0),
        (12, 13, FinishToStart, 0),
        (13, 14, FinishToStart, 0),
        (14, 15, StartToStart, 3),
        (15, 16, FinishToStart, 0),
        (14, 17, FinishToStart, 0),
        (14, 18, FinishToStart, 0),
        (16, 19, FinishToStart, 0),
        (19, 20, FinishToStart, 0),
        (17, 20, FinishToStart, 0),
        (18, 20, FinishToStart, 0),
        (20, 21, StartToStart, 1),
    ];
    for (p, q, kind, lag) in rels {
        s.relationships.push(Relationship {
            predecessor: p,
            successor: q,
            kind,
            lag_days: lag,
        });
    }
    s.relationships.push(Relationship {
        predecessor: 20,
        successor: 22,
        kind: FinishToStart,
        lag_days: 0,
    });
    s.relationships.push(Relationship {
        predecessor: 21,
        successor: 22,
        kind: FinishToStart,
        lag_days: 0,
    });
    s
}
