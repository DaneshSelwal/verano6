#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod doc;
mod gantt;
mod sample;

use std::path::PathBuf;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // `v6 --write-sample out.xer` writes the demo project as an XER file.
    if let [flag, out] = args.as_slice()
        && flag == "--write-sample"
    {
        let s = sample::sample_schedule();
        let r = v6_cpm::schedule(&s).ok();
        let bytes = v6_xer::new_xer(&s, r.as_ref()).to_bytes();
        if let Err(e) = std::fs::write(out, bytes) {
            eprintln!("could not write {out}: {e}");
            std::process::exit(1);
        }
        println!("wrote {out}");
        return Ok(());
    }
    // v6 [file.xer] [--demo] [--select ID] [--level] [--resources]
    //    [--window options|level|checks] [--screenshot out.png]
    let mut launch = app::Launch::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--screenshot" => launch.screenshot = it.next().map(PathBuf::from),
            "--select" => launch.select = it.next().cloned(),
            "--demo" => launch.demo = true,
            "--level" => launch.level = true,
            "--resources" => launch.resources = true,
            "--window" => launch.window = it.next().cloned(),
            _ if !a.starts_with("--") => launch.open = Some(PathBuf::from(a)),
            _ => {}
        }
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Verano 6")
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Verano 6",
        options,
        Box::new(move |cc| Ok(Box::new(app::V6App::new(cc, launch)))),
    )
}
