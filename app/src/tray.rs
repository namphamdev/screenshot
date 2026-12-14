//! The menu-bar (macOS) or notification-area (Windows) icon and its menu.

use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};
use snapr_core::Action;

use crate::app::{self, Main, main_do};

fn item(action: Action, s: &snapr_core::Settings) -> TrayItem {
    let mut label = action.label().to_owned();
    if cfg!(target_os = "windows") && let Some(accel) = s.shortcut(action) {
        label = format!("{label}\t{}", crate::ui::keycaps(&accel));
    }
    TrayItem::Action { id: action.id().to_owned(), label, enabled: true }
}

/// The menu, with recording controls while a recording runs.
pub fn menu(recording: bool) -> Vec<TrayItem> {
    let s = app::settings();
    let mut items = Vec::new();
    if recording {
        items.push(TrayItem::Action { id: "stop-recording".into(), label: "Stop Recording".into(), enabled: true });
        items.push(TrayItem::Action { id: "pause-recording".into(), label: "Pause or Resume Recording".into(), enabled: true });
        items.push(TrayItem::Separator);
    }
    for a in [Action::AllInOne, Action::CaptureArea, Action::CapturePreviousArea, Action::CaptureFullscreen, Action::CaptureWindow, Action::SelfTimer] {
        items.push(item(a, &s));
    }
    items.push(TrayItem::Separator);
    for a in [Action::ScrollingCapture, Action::CaptureText, Action::RecordVideo, Action::RecordGif] {
        items.push(item(a, &s));
    }
    items.push(TrayItem::Separator);
    items.push(item(Action::PinLastCapture, &s));
    if snapr_platform::desktop_icons::SUPPORTED {
        let hidden = snapr_platform::desktop_icons::visible() == Some(false);
        items.push(TrayItem::Check { id: Action::ToggleDesktopIcons.id().into(), label: "Hide Desktop Icons".into(), enabled: true, checked: hidden });
    }
    items.push(TrayItem::Separator);
    items.push(item(Action::OpenHistory, &s));
    items.push(item(Action::OpenSettings, &s));
    items.push(TrayItem::Separator);
    items.push(TrayItem::Action { id: "quit".into(), label: "Quit Snapr".into(), enabled: true });
    items
}

/// A camera-shutter glyph, drawn at 2x for a 22-point menu bar. A template image on macOS so it
/// follows the menu bar's colour.
pub fn icon() -> TrayIcon {
    const SIZE: u32 = 44;
    let c = (SIZE as f32 - 1.0) / 2.0;
    let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 - c, y as f32 - c);
            // A rounded-square frame with open corners (the "area" mark) and a dot in the middle.
            let ax = dx.abs();
            let ay = dy.abs();
            let frame = {
                let edge = ((ax.max(ay)) - 15.0).abs();
                let corner = ax > 7.0 && ay > 7.0;
                if corner { (1.8 - edge).clamp(0.0, 1.0) } else { 0.0 }
            };
            let dot = (5.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            let a = (frame.max(dot) * 255.0).round() as u8;
            let i = ((y * SIZE + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[20, 20, 20, a]);
        }
    }
    TrayIcon::rgba(SIZE, SIZE, px).template(true)
}

pub fn install(m: &mut Main) {
    let spec = TraySpec::new("app.snapr", "Snapr", icon()).tooltip("Snapr").menu(menu(false));
    let tray = Tray::new(spec, |event| match event {
        TrayEvent::Menu(id) => {
            let id = id.to_string();
            main_do(move |m, tx| on_menu(m, &id, tx));
        }
        TrayEvent::Activate { .. } => {}
        _ => {}
    });
    match tray {
        Ok(t) => *m.tray.lock().unwrap_or_else(|e| e.into_inner()) = Some(t),
        Err(e) => log::warn!("tray unavailable: {e}"),
    }
}

fn on_menu(m: &mut Main, id: &str, tx: &mut rune::Tx) {
    match id {
        "quit" => {
            crate::record::cancel(m);
            tx.quit();
        }
        "stop-recording" => crate::record::stop(m),
        "pause-recording" => crate::record::toggle_pause(m),
        other => {
            if let Some(action) = Action::from_id(other) {
                app::perform(m, action, tx);
                if action == Action::ToggleDesktopIcons
                    && let Ok(g) = m.tray.lock()
                    && let Some(t) = g.as_ref()
                {
                    t.set_menu(menu(m.recording.is_some()));
                }
            }
        }
    }
}

/// Rebuilds the menu, after a shortcut or setting it shows changed.
pub fn refresh(m: &Main) {
    if let Some(t) = m.tray.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        t.set_menu(menu(m.recording.is_some()));
    }
}
