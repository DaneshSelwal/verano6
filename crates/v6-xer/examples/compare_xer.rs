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
    let x = XerFile::parse(&std::fs::read(&path).expect("read")).expect("parse");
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
