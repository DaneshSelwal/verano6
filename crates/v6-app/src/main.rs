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
