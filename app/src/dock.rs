//! The Dock icon. Snapr lives in the menu bar, but while one of its ordinary windows (the
//! editor, history, settings) is open it shows a Dock icon, as CleanShot X does, so the window
//! can be found again with ⌘Tab or the Dock after switching to another app.

use std::sync::Mutex;
use std::time::Duration;

use rune::WindowHandle;

struct Tracked {
    handle: WindowHandle,
    /// Whether the window has drawn a frame: before that it is still opening, not closed.
    seen: bool,
}

static WINDOWS: Mutex<Vec<Tracked>> = Mutex::new(Vec::new());

/// Shows the Dock icon until `handle`'s window, and every other tracked one, is closed.
pub fn track(handle: WindowHandle) {
    let start_watcher = {
        let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        let was_empty = windows.is_empty();
        if !windows.iter().any(|t| t.handle.key() == handle.key()) {
            windows.push(Tracked { handle, seen: false });
        }
        was_empty
    };
    if let Some(app) = crate::app::app() {
        app.set_dock_icon(true);
    }
    if start_watcher {
        std::thread::spawn(watch);
    }
}

fn open(t: &mut Tracked) -> bool {
    if t.handle.is_closed() {
        return false;
    }
    if t.handle.is_ready() {
        t.seen = true;
        return true;
    }
    // Not drawn yet: still opening, unless it had drawn before (then it was closed or hidden).
    !t.seen
}

fn watch() {
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        windows.retain_mut(open);
        if windows.is_empty() {
            if let Some(app) = crate::app::app() {
                app.set_dock_icon(false);
            }
            return;
        }
    }
}
