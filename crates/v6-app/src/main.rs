#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod doc;
mod gantt;
mod help;
mod pdf;
mod report;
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
    // `v6 [file.xer | --demo] --pdf out.pdf [--paper a4|a3|letter|tabloid]
    // [--group CODE_TYPE|none]` writes the Gantt report without a window.
    if let Some(i) = args.iter().position(|a| a == "--pdf") {
        return export_pdf(&args, i);
    }
    // v6 [file.xer] [--demo] [--select ID] [--level] [--resources]
    //    [--window options|level|checks] [--project SHORT_NAME]
    //    [--filter Critical] [--baseline] [--group CODE_TYPE|none]
    //    [--screenshot out.png]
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
            "--project" => launch.project = it.next().cloned(),
            "--filter" => launch.filter = it.next().cloned(),
            "--baseline" => launch.baseline = true,
            "--group" => launch.group = it.next().cloned(),
            _ if !a.starts_with("--") => launch.open = Some(PathBuf::from(a)),
            _ => {}
        }
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Verano 6")
            .with_inner_size([1400.0, 860.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Verano 6",
        options,
        Box::new(move |cc| Ok(Box::new(app::V6App::new(cc, launch)))),
    )
}

/// Headless PDF export for scripts and batch printing.
fn export_pdf(args: &[String], i: usize) -> eframe::Result {
    let fail = |m: String| -> ! {
        eprintln!("{m}");
        std::process::exit(1)
    };
    let out = args
        .get(i + 1)
        .unwrap_or_else(|| fail("--pdf needs an output file".into()));
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|k| args.get(k + 1))
            .map(String::as_str)
    };
    let paper = match value("--paper").map(str::to_ascii_lowercase).as_deref() {
        Some("a4") => report::Paper::A4,
        Some("letter") => report::Paper::Letter,
        Some("tabloid") => report::Paper::Tabloid,
        _ => report::Paper::A3,
    };
    let flags_with_values = ["--pdf", "--paper", "--group", "--project"];
    let file = args.iter().enumerate().find(|(k, a)| {
        !a.starts_with("--") && (*k == 0 || !flags_with_values.contains(&args[k - 1].as_str()))
    });
    let (schedule, xer) = match file {
        Some((_, f)) => {
            let bytes =
                std::fs::read(f).unwrap_or_else(|e| fail(format!("could not read {f}: {e}")));
            let x =
                v6_xer::read_schedule_file(&bytes).unwrap_or_else(|e| fail(format!("{f}: {e:?}")));
            let s = match value("--project") {
                Some(code) => v6_xer::project_list(&x)
                    .into_iter()
                    .find(|(_, c, _)| c == code)
                    .map(|(id, _, _)| v6_xer::load_project(&x, id))
                    .unwrap_or_else(|| fail(format!("no project {code} in {f}"))),
                None => v6_xer::load_schedule(&x),
            }
            .unwrap_or_else(|e| fail(format!("{f}: {e:?}")));
            (s, Some(x))
        }
        None => (sample::sample_schedule(), None),
    };
    let mut doc = doc::Doc::new(schedule, xer, None);
    if let Some(g) = value("--group") {
        doc.layout.group = if g.eq_ignore_ascii_case("none") {
            doc::Grouping::None
        } else {
            doc.schedule
                .code_types
                .iter()
                .find(|t| t.name.eq_ignore_ascii_case(g))
                .map_or(doc::Grouping::Wbs, |t| doc::Grouping::Code(t.id))
        };
        doc.rebuild_rows(&Default::default());
    }
    let pdf = report::gantt_pdf(&doc, paper, chrono::Local::now().date_naive());
    if let Err(e) = doc::write_atomic(std::path::Path::new(out), &pdf.to_bytes()) {
        fail(format!("could not write {out}: {e}"));
    }
    println!("wrote {out} ({} pages)", pdf.page_count());
    Ok(())
}

/// The window / taskbar / dock icon, built into the binary.
fn app_icon() -> eframe::egui::IconData {
    let decoded = (|| {
        let dec = png::Decoder::new(std::io::Cursor::new(
            include_bytes!("../../../assets/icon.png").as_slice(),
        ));
        let mut reader = dec.read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        (info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight).then(
            || eframe::egui::IconData {
                rgba: buf[..info.buffer_size()].to_vec(),
                width: info.width,
                height: info.height,
            },
        )
    })();
    decoded.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_icon_decodes() {
        let icon = super::app_icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        assert_eq!(icon.rgba[3], 0, "corner should be transparent");
    }
}
