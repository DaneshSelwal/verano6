//! Recalculate every project in an XER file and compare V6's dates with the
//! dates P6 stored in it.
//!
//! cargo run -p v6-xer --example compare_xer -- file.xer [mismatches-to-show] [--level]
//!
//! With `--level`, resources are leveled with the file's own leveling
//! settings before comparing (for exports that P6 leveled).

use v6_xer::{XerFile, load_project, project_list};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level = args.iter().any(|a| a == "--level");
    let mut args = args.into_iter().filter(|a| a != "--level");
    let path = args
        .next()
        .expect("usage: compare_xer file.xer [n] [--level]");
    let show: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(5);
    // XER or P6 XML.
    let x = v6_xer::read_schedule_file(&std::fs::read(&path).expect("read")).expect("parse");
    for (pid, name, n) in project_list(&x) {
        if n == 0 {
            continue;
        }
        let s = match load_project(&x, pid) {
            Ok(s) => s,
            Err(e) => {
                println!("{name}: load error {e:?}");
                continue;
            }
        };
        let r = if level {
            v6_cpm::level::level(&s, &s.level).map(|(r, _)| r)
        } else {
            v6_cpm::schedule(&s)
        };
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                println!("{name}: schedule error {e:?}");
                continue;
            }
        };
        // Saving without edits must keep every activity and relationship.
        let mut y = x.clone();
        v6_xer::update_xer(&mut y, &s, &r);
        let rows = |f: &XerFile, t: &str| f.table(t).map(|t| t.rows.len()).unwrap_or(0);
        let reread =
            load_project(&XerFile::parse(&y.to_bytes()).expect("reparse"), pid).expect("reload");
        if rows(&x, "TASK") != rows(&y, "TASK")
            || rows(&x, "TASKPRED") != rows(&y, "TASKPRED")
            || reread.relationships != s.relationships
            || reread.activities.len() != s.activities.len()
        {
            println!("{name}: saving changed the file's activities or relationships!");
        }
        let c = v6_cpm::compare::compare(&s, &r);
        println!(
            "{name:<20} dd {}  acts {n:>3}  compared {:>3}  matched {:>3}  mismatches {}",
            s.project.data_date,
            c.compared,
            c.matched,
            c.mismatches.len()
        );
        for m in c.mismatches.iter().take(show) {
            let a = s.activity(m.activity).unwrap();
            println!(
                "    {:<10} {:<40.40} {:<12} v6 {:<12} p6 {}",
                a.code,
                a.name,
                m.field.label(),
                m.v6,
                m.reference
            );
        }
    }
}
