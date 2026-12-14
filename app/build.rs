//! Embeds the app icon (and version info) into Snapr.exe when building for Windows.
//! On macOS the icon ships in the .app bundle instead (see scripts/package-macos.sh).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../assets/icon/snapr.ico");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../assets/icon/snapr.ico")
            .set("ProductName", "Snapr")
            .set("FileDescription", "Snapr");
        if let Err(e) = res.compile() {
            panic!("embedding the Windows icon failed: {e}");
        }
    }
}
