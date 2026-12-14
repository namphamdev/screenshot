//! Small integrations with the operating system.

/// Desktop icons: hide them for clean screenshots and show them again.
pub mod desktop_icons {
    /// Whether this platform can hide desktop icons.
    pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

    /// `Some(true)` when icons are showing, `None` when unknown.
    pub fn visible() -> Option<bool> {
        super::imp::icons_visible()
    }

    /// Show or hide the icons. Returns whether it worked.
    pub fn set_visible(show: bool) -> bool {
        super::imp::set_icons_visible(show)
    }

    pub fn toggle() -> bool {
        match visible() {
            Some(v) => set_visible(!v),
            None => false,
        }
    }
}

/// Play the capture sound.
pub fn play_capture_sound() {
    imp::play_capture_sound();
}

#[cfg(target_os = "macos")]
mod imp {
    use std::process::Command;

    // Finder draws the desktop; its CreateDesktop preference controls the
    // icons. Finder has to restart for the change to show, which takes
    // about a second and keeps open Finder windows.
    pub fn icons_visible() -> Option<bool> {
        let out = Command::new("defaults")
            .args(["read", "com.apple.finder", "CreateDesktop"])
            .output()
            .ok()?;
        if !out.status.success() {
            return Some(true); // never set: Finder's default is to show them
        }
        let v = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
        Some(!(v == "0" || v == "false" || v == "no"))
    }

    pub fn set_icons_visible(show: bool) -> bool {
        let ok = Command::new("defaults")
            .args([
                "write",
                "com.apple.finder",
                "CreateDesktop",
                "-bool",
                if show { "true" } else { "false" },
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            let _ = Command::new("killall").arg("Finder").status();
        }
        ok
    }

    pub fn play_capture_sound() {
        const SOUNDS: [&str; 2] = [
            "/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/Screen Capture.aif",
            "/System/Library/Components/CoreAudio.component/Contents/SharedSupport/SystemSounds/system/Grab.aif",
        ];
        if let Some(path) = SOUNDS.iter().find(|p| std::path::Path::new(p).exists()) {
            let _ = Command::new("afplay").arg(path).spawn();
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, FindWindowW, IsWindowVisible, SW_HIDE, SW_SHOW, ShowWindow,
    };
    use windows::core::{BOOL, w};

    /// The list view that draws the icons. It lives under `Progman`, or
    /// under a `WorkerW` window when a wallpaper slideshow is running.
    fn icon_view() -> Option<HWND> {
        unsafe {
            if let Ok(progman) = FindWindowW(w!("Progman"), None) {
                if let Ok(def) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) {
                    if let Ok(list) = FindWindowExW(Some(def), None, w!("SysListView32"), None) {
                        return Some(list);
                    }
                }
            }
            let mut found = HWND::default();
            unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
                unsafe {
                    if let Ok(def) = FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None) {
                        if let Ok(list) = FindWindowExW(Some(def), None, w!("SysListView32"), None) {
                            *(out.0 as *mut HWND) = list;
                            return BOOL(0);
                        }
                    }
                    BOOL(1)
                }
            }
            let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut HWND as isize));
            (!found.is_invalid()).then_some(found)
        }
    }

    pub fn icons_visible() -> Option<bool> {
        let view = icon_view()?;
        Some(unsafe { IsWindowVisible(view) }.as_bool())
    }

    pub fn set_icons_visible(show: bool) -> bool {
        match icon_view() {
            Some(view) => {
                let _ = unsafe { ShowWindow(view, if show { SW_SHOW } else { SW_HIDE }) };
                true
            }
            None => false,
        }
    }

    pub fn play_capture_sound() {
        use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
        // The camera-shutter style system sound used by the Snipping Tool
        // is not public; fall back to the standard notification sound.
        let _ = unsafe {
            PlaySoundW(w!("SystemAsterisk"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT)
        };
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    pub fn icons_visible() -> Option<bool> {
        None
    }

    pub fn set_icons_visible(_show: bool) -> bool {
        false
    }

    pub fn play_capture_sound() {}
}
