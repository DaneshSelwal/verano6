//! Embed the app icon and version details in the Windows .exe.
//! (macOS uses assets/icon.icns in the app bundle; see scripts/bundle-macos.sh.)

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon.ico");
        res.set("ProductName", "Verano 6");
        res.set("FileDescription", "Verano 6 planning and scheduling");
        if let Err(e) = res.compile() {
            // A missing resource compiler should not stop a local build,
            // but release builds on CI must carry the icon.
            if std::env::var_os("CI").is_some() {
                panic!("could not embed the Windows icon: {e}");
            }
            println!("cargo:warning=could not embed the Windows icon: {e}");
        }
    }
}
