//! Snapr: screenshots, screen recording, annotation and OCR for macOS and Windows, built with
//! Rune. The app runs in the menu bar (system tray on Windows) with global shortcuts; see
//! `app.rs` for the flow.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod editor;
mod history_win;
mod icons;
mod picker;
mod pin;
mod preview;
mod quick;
mod record;
mod scroll;
mod settings_win;
mod tray;
mod ui;

/// Inter, the app's typeface (SIL Open Font License, see assets/fonts).
pub static FONTS: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
];

fn main() {
    rune::set_app_id("io.github.namphamdev.snapr");
    // `snapr --preview NAME` shows one screen with sample data, for development and for
    // headless snapshots (`--snap out.png`).
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--preview") {
        let name = args.get(i + 1).cloned().unwrap_or_default();
        let rest = args.iter().skip(i + 2).cloned().collect();
        preview::run(&name, rest);
        return;
    }
    app::run();
}
