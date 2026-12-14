//! Screen capture for Snapr.
//!
//! Every rectangle here is in *native global* coordinates: macOS points
//! (Core Graphics space, origin at the top-left of the main display) or
//! Windows desktop pixels. Rune's `Display::native_bounds()` uses the same
//! space, which is what lets the picker overlays line up with the pixels.
//!
//! On macOS and Windows the work is done by [`xcap`]. Other platforms (the
//! Linux CI machine and headless previews) get a synthetic desktop so the
//! rest of the app can be exercised without a real screen.

use image::RgbaImage;
use snapr_core::Rect;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod synthetic;

#[cfg(any(target_os = "macos", target_os = "windows"))]
use native as backend;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use synthetic as backend;

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("screen recording permission is missing")]
    PermissionDenied,
    #[error("no display contains that area")]
    NoDisplay,
    #[error("the window is gone")]
    WindowGone,
    #[error("the area is empty")]
    Empty,
    #[error("capture failed: {0}")]
    Backend(String),
}

pub type Result<T> = std::result::Result<T, CaptureError>;

/// One physical display.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayInfo {
    pub id: u32,
    pub name: String,
    /// Bounds in native global coordinates.
    pub bounds: Rect,
    /// Pixels per native unit (2.0 on a Retina display, 1.0 on Windows
    /// where native units already are pixels).
    pub scale: f64,
    pub primary: bool,
}

/// A captured display: its geometry plus the frozen pixels.
#[derive(Clone, Debug)]
pub struct DisplayShot {
    pub display: DisplayInfo,
    pub image: RgbaImage,
}

impl DisplayShot {
    /// Pixels per native unit measured from the image itself, which is
    /// more reliable than the reported scale on mixed-DPI setups.
    pub fn pixel_scale(&self) -> f64 {
        if self.display.bounds.w <= 0.0 {
            return self.display.scale;
        }
        self.image.width() as f64 / self.display.bounds.w
    }

    /// Copy a native-space rectangle out of this shot. The rectangle is
    /// clipped to the display.
    pub fn crop_native(&self, rect: Rect) -> Option<RgbaImage> {
        let clipped = rect.intersect(&self.display.bounds)?;
        let s = self.pixel_scale();
        let x = ((clipped.x - self.display.bounds.x) * s).round().max(0.0) as u32;
        let y = ((clipped.y - self.display.bounds.y) * s).round().max(0.0) as u32;
        let w = (clipped.w * s).round() as u32;
        let h = (clipped.h * s).round() as u32;
        let w = w.min(self.image.width().saturating_sub(x));
        let h = h.min(self.image.height().saturating_sub(y));
        if w == 0 || h == 0 {
            return None;
        }
        Some(image::imageops::crop_imm(&self.image, x, y, w, h).to_image())
    }
}

/// A top-level window that can be picked.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowInfo {
    pub id: u32,
    pub pid: u32,
    pub app: String,
    pub title: String,
    pub bounds: Rect,
    /// Front-to-back order, 0 is front-most.
    pub order: usize,
    pub focused: bool,
}

impl WindowInfo {
    pub fn label(&self) -> String {
        match (self.app.is_empty(), self.title.is_empty()) {
            (false, false) => format!("{} — {}", self.app, self.title),
            (false, true) => self.app.clone(),
            (true, false) => self.title.clone(),
            (true, true) => "Window".to_string(),
        }
    }
}

/// The displays attached right now.
pub fn displays() -> Result<Vec<DisplayInfo>> {
    backend::displays()
}

/// Freeze every display. This is what the area picker shows.
pub fn capture_all() -> Result<Vec<DisplayShot>> {
    backend::capture_all()
}

/// Capture one display.
pub fn capture_display(id: u32) -> Result<DisplayShot> {
    backend::capture_display(id)
}

/// The windows that can be picked, front-most first. Our own windows,
/// minimized windows and tiny helper windows are left out.
pub fn windows() -> Result<Vec<WindowInfo>> {
    let mut list = backend::windows()?;
    let own = std::process::id();
    list.retain(|w| w.pid != own && w.bounds.w >= 40.0 && w.bounds.h >= 30.0);
    list.sort_by_key(|w| w.order);
    for (i, w) in list.iter_mut().enumerate() {
        w.order = i;
    }
    Ok(list)
}

/// Capture one window by id, including the parts hidden behind others.
pub fn capture_window(id: u32) -> Result<RgbaImage> {
    backend::capture_window(id)
}

/// Capture a native rectangle live (no frozen frame). An area that spans
/// two displays is stitched from both, using the highest pixel density.
pub fn capture_rect(rect: Rect) -> Result<RgbaImage> {
    if rect.w < 1.0 || rect.h < 1.0 {
        return Err(CaptureError::Empty);
    }
    let shots: Vec<DisplayShot> = backend::capture_all()?
        .into_iter()
        .filter(|s| s.display.bounds.intersect(&rect).is_some())
        .collect();
    compose(&shots, rect).ok_or(CaptureError::NoDisplay)
}

/// Put a native rectangle together from frozen display shots.
pub fn compose(shots: &[DisplayShot], rect: Rect) -> Option<RgbaImage> {
    let touching: Vec<&DisplayShot> = shots
        .iter()
        .filter(|s| s.display.bounds.intersect(&rect).is_some())
        .collect();
    match touching.as_slice() {
        [] => None,
        [one] => one.crop_native(rect),
        many => {
            let scale = many
                .iter()
                .map(|s| s.pixel_scale())
                .fold(1.0_f64, f64::max);
            let w = (rect.w * scale).round().max(1.0) as u32;
            let h = (rect.h * scale).round().max(1.0) as u32;
            let mut out = RgbaImage::new(w, h);
            for shot in many {
                let Some(part) = shot.display.bounds.intersect(&rect) else {
                    continue;
                };
                let Some(pixels) = shot.crop_native(part) else {
                    continue;
                };
                let tw = (part.w * scale).round().max(1.0) as u32;
                let th = (part.h * scale).round().max(1.0) as u32;
                let pixels = if pixels.width() != tw || pixels.height() != th {
                    image::imageops::resize(&pixels, tw, th, image::imageops::FilterType::Triangle)
                } else {
                    pixels
                };
                let x = ((part.x - rect.x) * scale).round() as i64;
                let y = ((part.y - rect.y) * scale).round() as i64;
                image::imageops::replace(&mut out, &pixels, x, y);
            }
            Some(out)
        }
    }
}

/// Whether the app may capture the screen. On macOS this asks Core
/// Graphics; elsewhere capture is always allowed.
pub fn has_permission() -> bool {
    backend::has_permission()
}

/// Whether captures are real or synthetic (Linux / CI).
pub const IS_SYNTHETIC: bool = cfg!(not(any(target_os = "macos", target_os = "windows")));

#[cfg(test)]
mod tests;

/// Ask for screen-capture permission (macOS shows the system prompt once).
pub fn request_permission() -> bool {
    backend::request_permission()
}
