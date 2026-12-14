//! User settings, kept as TOML in [`crate::paths::settings_file`]. Every field has a default, so
//! files written by older versions keep loading.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    #[default]
    Png,
    Jpeg,
    Webp,
}

impl ImageFormat {
    pub const ALL: [ImageFormat; 3] = [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Webp];
    pub fn extension(self) -> &'static str {
        match self { ImageFormat::Png => "png", ImageFormat::Jpeg => "jpg", ImageFormat::Webp => "webp" }
    }
    pub fn label(self) -> &'static str {
        match self { ImageFormat::Png => "PNG", ImageFormat::Jpeg => "JPEG", ImageFormat::Webp => "WebP" }
    }
}

/// How hard to compress a video when it is saved or exported. `Original` keeps the recording as
/// it is when nothing else changes, and re-encodes at recording quality when it must.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VideoQuality {
    #[default]
    Original,
    High,
    Medium,
    Low,
}

impl VideoQuality {
    pub const ALL: [VideoQuality; 4] = [VideoQuality::Original, VideoQuality::High, VideoQuality::Medium, VideoQuality::Low];
    pub fn label(self) -> &'static str {
        match self {
            VideoQuality::Original => "Original",
            VideoQuality::High => "High",
            VideoQuality::Medium => "Medium",
            VideoQuality::Low => "Low",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    #[default]
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // General
    pub save_dir: PathBuf,
    pub format: ImageFormat,
    /// 1–100, for JPEG.
    pub jpeg_quality: u8,
    pub file_name_template: String,
    /// Save Retina captures at 1x (half size) instead of their full pixel size.
    pub downscale_retina: bool,
    pub copy_after_capture: bool,
    pub save_after_capture: bool,
    pub show_quick_access: bool,
    pub play_sound: bool,
    pub launch_at_login: bool,
    pub theme: Theme,
    pub hide_desktop_icons_while_capturing: bool,

    // Capture
    pub show_magnifier: bool,
    pub show_crosshair: bool,
    /// Add a soft shadow and transparent margin around window captures.
    pub window_shadow: bool,
    pub self_timer_seconds: u32,

    // Quick Access overlay
    pub quick_access_corner: Corner,
    /// Close the overlay after this many seconds; 0 keeps it until closed.
    pub quick_access_close_after: u32,

    // Recording
    pub record_fps: u32,
    pub record_show_cursor: bool,
    pub gif_fps: u32,
    pub gif_max_width: u32,
    pub record_countdown: bool,
    /// Compression for recordings saved from Quick Access or right after recording.
    pub video_quality: VideoQuality,

    // History
    pub history_enabled: bool,
    /// Delete history items older than this many days; 0 keeps them forever.
    pub history_keep_days: u32,

    /// Global shortcuts by action id. A missing entry uses the default, an empty string none.
    pub shortcuts: BTreeMap<String, String>,

    /// The last area captured with the area picker, in native global coordinates.
    pub previous_area: Option<crate::Rect>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            save_dir: crate::paths::default_save_dir(),
            format: ImageFormat::Png,
            jpeg_quality: 90,
            file_name_template: crate::naming::DEFAULT_TEMPLATE.to_owned(),
            downscale_retina: false,
            copy_after_capture: false,
            save_after_capture: false,
            show_quick_access: true,
            play_sound: true,
            launch_at_login: false,
            theme: Theme::System,
            hide_desktop_icons_while_capturing: false,
            show_magnifier: true,
            show_crosshair: true,
            window_shadow: true,
            self_timer_seconds: 5,
            quick_access_corner: Corner::BottomLeft,
            quick_access_close_after: 0,
            record_fps: 30,
            record_show_cursor: true,
            gif_fps: 15,
            gif_max_width: 960,
            record_countdown: true,
            video_quality: VideoQuality::Original,
            history_enabled: true,
            history_keep_days: 30,
            shortcuts: BTreeMap::new(),
            previous_area: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("couldn't read or write settings: {0}")]
    Io(#[from] std::io::Error),
    #[error("settings file is not valid: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("couldn't encode settings: {0}")]
    Encode(#[from] toml::ser::Error),
}

impl Settings {
    /// Loads the settings, or the defaults when there is no file yet. A broken file is kept
    /// aside as `settings.toml.bak` and the defaults are used.
    pub fn load_or_default(path: &Path) -> Settings {
        match Self::load(path) {
            Ok(s) => s,
            Err(SettingsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(_) => {
                let _ = std::fs::rename(path, path.with_extension("toml.bak"));
                Settings::default()
            }
        }
    }

    pub fn load(path: &Path) -> Result<Settings, SettingsError> {
        let text = std::fs::read_to_string(path)?;
        let mut s: Settings = toml::from_str(&text)?;
        s.sanitize();
        Ok(s)
    }

    /// Writes atomically (temp file, then rename).
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir)?; }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn sanitize(&mut self) {
        self.jpeg_quality = self.jpeg_quality.clamp(1, 100);
        self.record_fps = self.record_fps.clamp(5, 60);
        self.gif_fps = self.gif_fps.clamp(2, 30);
        self.gif_max_width = self.gif_max_width.clamp(160, 3840);
        self.self_timer_seconds = self.self_timer_seconds.clamp(1, 60);
    }

    /// The shortcut for `action`: the user's choice, else the default. `None` means no shortcut.
    pub fn shortcut(&self, action: Action) -> Option<String> {
        match self.shortcuts.get(action.id()) {
            Some(s) if s.trim().is_empty() => None,
            Some(s) => Some(s.clone()),
            None => action.default_shortcut().map(str::to_owned),
        }
    }

    pub fn set_shortcut(&mut self, action: Action, accelerator: Option<String>) {
        match accelerator {
            Some(a) if Some(a.as_str()) == action.default_shortcut() => { self.shortcuts.remove(action.id()); }
            Some(a) => { self.shortcuts.insert(action.id().to_owned(), a); }
            None => { self.shortcuts.insert(action.id().to_owned(), String::new()); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_toml() {
        let dir = std::env::temp_dir().join(format!("snapr-settings-{}", std::process::id()));
        let path = dir.join("settings.toml");
        let mut s = Settings { format: ImageFormat::Jpeg, record_fps: 60, video_quality: VideoQuality::Medium, ..Settings::default() };
        s.set_shortcut(Action::CaptureArea, Some("cmd+shift+2".into()));  // differs from every platform default
        s.set_shortcut(Action::OpenHistory, None);
        s.save(&path).unwrap();
        let back = Settings::load(&path).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.shortcut(Action::CaptureArea).as_deref(), Some("cmd+shift+2"));
        assert_eq!(back.shortcut(Action::OpenHistory), None);
        assert_eq!(back.shortcut(Action::CaptureFullscreen).as_deref(), Action::CaptureFullscreen.default_shortcut());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn partial_files_fill_in_defaults() {
        let s: Settings = toml::from_str("format = \"webp\"\n").unwrap();
        assert_eq!(s.format, ImageFormat::Webp);
        assert!(s.show_quick_access);
    }

    #[test]
    fn broken_file_is_moved_aside() {
        let dir = std::env::temp_dir().join(format!("snapr-settings-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.toml");
        std::fs::write(&path, "format = [").unwrap();
        let s = Settings::load_or_default(&path);
        assert_eq!(s, Settings::default());
        assert!(path.with_extension("toml.bak").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn setting_the_default_shortcut_removes_the_override() {
        let mut s = Settings::default();
        s.set_shortcut(Action::CaptureArea, Action::CaptureArea.default_shortcut().map(str::to_owned));
        assert!(s.shortcuts.is_empty());
    }
}
