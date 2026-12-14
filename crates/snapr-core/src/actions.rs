//! Every action a global shortcut or the tray menu can start.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    AllInOne,
    CaptureArea,
    CaptureWindow,
    CaptureFullscreen,
    CapturePreviousArea,
    CaptureText,
    ScrollingCapture,
    SelfTimer,
    RecordVideo,
    RecordGif,
    PinLastCapture,
    ToggleDesktopIcons,
    OpenHistory,
    OpenSettings,
}

impl Action {
    pub const ALL: [Action; 14] = [
        Action::AllInOne,
        Action::CaptureArea,
        Action::CaptureWindow,
        Action::CaptureFullscreen,
        Action::CapturePreviousArea,
        Action::CaptureText,
        Action::ScrollingCapture,
        Action::SelfTimer,
        Action::RecordVideo,
        Action::RecordGif,
        Action::PinLastCapture,
        Action::ToggleDesktopIcons,
        Action::OpenHistory,
        Action::OpenSettings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::AllInOne => "All-in-one",
            Action::CaptureArea => "Capture area",
            Action::CaptureWindow => "Capture window",
            Action::CaptureFullscreen => "Capture fullscreen",
            Action::CapturePreviousArea => "Capture previous area",
            Action::CaptureText => "Capture text (OCR)",
            Action::ScrollingCapture => "Scrolling capture",
            Action::SelfTimer => "Self-timer",
            Action::RecordVideo => "Record screen",
            Action::RecordGif => "Record GIF",
            Action::PinLastCapture => "Pin last capture",
            Action::ToggleDesktopIcons => "Hide desktop icons",
            Action::OpenHistory => "Open history",
            Action::OpenSettings => "Settings",
        }
    }

    /// A stable id, used for tray menu items and the shortcut ids the desktop shows.
    pub fn id(self) -> &'static str {
        match self {
            Action::AllInOne => "all_in_one",
            Action::CaptureArea => "capture_area",
            Action::CaptureWindow => "capture_window",
            Action::CaptureFullscreen => "capture_fullscreen",
            Action::CapturePreviousArea => "capture_previous_area",
            Action::CaptureText => "capture_text",
            Action::ScrollingCapture => "scrolling_capture",
            Action::SelfTimer => "self_timer",
            Action::RecordVideo => "record_video",
            Action::RecordGif => "record_gif",
            Action::PinLastCapture => "pin_last_capture",
            Action::ToggleDesktopIcons => "toggle_desktop_icons",
            Action::OpenHistory => "open_history",
            Action::OpenSettings => "open_settings",
        }
    }

    pub fn from_id(id: &str) -> Option<Action> { Action::ALL.into_iter().find(|a| a.id() == id) }

    /// Default global shortcut, in the form `rune::Shortcut` prints (`super` is ⌘ / Win).
    ///
    /// On macOS the defaults follow CleanShot X: ⌘⇧3 fullscreen, ⌘⇧4 area, ⌘⇧5 all-in-one,
    /// ⌥⌘⇧4 previous area. They only fire once macOS's own screenshot shortcuts are turned off
    /// (System Settings › Keyboard › Keyboard Shortcuts › Screenshots), as with CleanShot X.
    /// Elsewhere the defaults stay on Alt+Shift.
    pub fn default_shortcut(self) -> Option<&'static str> {
        if cfg!(target_os = "macos") {
            return Some(match self {
                Action::CaptureFullscreen => "shift+super+3",
                Action::CaptureArea => "shift+super+4",
                Action::AllInOne => "shift+super+5",
                Action::CapturePreviousArea => "alt+shift+super+4",
                Action::CaptureWindow => "alt+shift+3",
                Action::RecordVideo => "alt+shift+5",
                Action::RecordGif => "alt+shift+6",
                Action::CaptureText => "alt+shift+7",
                Action::ScrollingCapture => "alt+shift+8",
                Action::SelfTimer => "alt+shift+9",
                Action::OpenHistory => "alt+shift+h",
                Action::PinLastCapture => "alt+shift+p",
                Action::ToggleDesktopIcons | Action::OpenSettings => return None,
            });
        }
        Some(match self {
            Action::CaptureFullscreen => "alt+shift+1",
            Action::CaptureArea => "alt+shift+2",
            Action::CaptureWindow => "alt+shift+3",
            Action::CapturePreviousArea => "alt+shift+4",
            Action::RecordVideo => "alt+shift+5",
            Action::RecordGif => "alt+shift+6",
            Action::CaptureText => "alt+shift+7",
            Action::ScrollingCapture => "alt+shift+8",
            Action::SelfTimer => "alt+shift+9",
            Action::AllInOne => "alt+shift+0",
            Action::OpenHistory => "alt+shift+h",
            Action::PinLastCapture => "alt+shift+p",
            Action::ToggleDesktopIcons | Action::OpenSettings => return None,
        })
    }

    /// Whether the action starts the area picker.
    pub fn uses_picker(self) -> bool {
        matches!(
            self,
            Action::AllInOne
                | Action::CaptureArea
                | Action::CaptureWindow
                | Action::CaptureText
                | Action::ScrollingCapture
                | Action::SelfTimer
                | Action::RecordVideo
                | Action::RecordGif
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for a in Action::ALL {
            assert!(seen.insert(a.id()));
            assert_eq!(Action::from_id(a.id()), Some(a));
        }
    }

    #[test]
    fn default_shortcuts_do_not_collide() {
        let mut seen = std::collections::HashSet::new();
        for a in Action::ALL {
            if let Some(s) = a.default_shortcut() { assert!(seen.insert(s), "{s} used twice"); }
        }
    }
}
