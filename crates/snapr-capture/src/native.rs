//! macOS and Windows capture through `xcap`.

use super::{CaptureError, DisplayInfo, DisplayShot, Result, WindowInfo};
use image::RgbaImage;
use snapr_core::Rect;
use xcap::{Monitor, Window};

fn err(e: xcap::XCapError) -> CaptureError {
    let text = e.to_string();
    if text.to_ascii_lowercase().contains("permission") {
        CaptureError::PermissionDenied
    } else {
        CaptureError::Backend(text)
    }
}

fn info(m: &Monitor) -> Result<DisplayInfo> {
    Ok(DisplayInfo {
        id: m.id().map_err(err)?,
        name: m.friendly_name().or_else(|_| m.name()).unwrap_or_default(),
        bounds: Rect::new(
            m.x().map_err(err)? as f64,
            m.y().map_err(err)? as f64,
            m.width().map_err(err)? as f64,
            m.height().map_err(err)? as f64,
        ),
        scale: m.scale_factor().unwrap_or(1.0) as f64,
        primary: m.is_primary().unwrap_or(false),
    })
}

pub fn displays() -> Result<Vec<DisplayInfo>> {
    Monitor::all().map_err(err)?.iter().map(info).collect()
}

fn shot(m: &Monitor) -> Result<DisplayShot> {
    Ok(DisplayShot {
        display: info(m)?,
        image: m.capture_image().map_err(err)?,
    })
}

pub fn capture_all() -> Result<Vec<DisplayShot>> {
    let count = Monitor::all().map_err(err)?.len();
    // Capture on one thread per display so a multi-monitor freeze feels
    // like a single instant. Monitor handles are not Send on Windows, so
    // each thread looks its display up again.
    let results: Vec<Result<DisplayShot>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..count)
            .map(|i| {
                scope.spawn(move || {
                    let all = Monitor::all().map_err(err)?;
                    let m = all.get(i).ok_or(CaptureError::NoDisplay)?;
                    shot(m)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err(CaptureError::Backend("capture thread panicked".into())))
            })
            .collect()
    });
    results.into_iter().collect()
}

pub fn capture_display(id: u32) -> Result<DisplayShot> {
    let monitors = Monitor::all().map_err(err)?;
    let m = monitors
        .iter()
        .find(|m| m.id().ok() == Some(id))
        .ok_or(CaptureError::NoDisplay)?;
    shot(m)
}

pub fn windows() -> Result<Vec<WindowInfo>> {
    // Both backends list windows front-most first.
    let all = Window::all().map_err(err)?;
    let mut out = Vec::with_capacity(all.len());
    for (order, w) in all.iter().enumerate() {
        if w.is_minimized().unwrap_or(false) {
            continue;
        }
        let (Ok(x), Ok(y), Ok(width), Ok(height)) = (w.x(), w.y(), w.width(), w.height()) else {
            continue;
        };
        out.push(WindowInfo {
            id: w.id().map_err(err)?,
            pid: w.pid().unwrap_or(0),
            app: w.app_name().unwrap_or_default(),
            title: w.title().unwrap_or_default(),
            bounds: Rect::new(x as f64, y as f64, width as f64, height as f64),
            order,
            focused: w.is_focused().unwrap_or(false),
        });
    }
    Ok(out)
}

pub fn capture_window(id: u32) -> Result<RgbaImage> {
    let all = Window::all().map_err(err)?;
    let w = all
        .iter()
        .find(|w| w.id().ok() == Some(id))
        .ok_or(CaptureError::WindowGone)?;
    w.capture_image().map_err(err)
}

#[cfg(target_os = "macos")]
pub fn has_permission() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    // SAFETY: a plain query with no arguments, available since macOS 10.15.
    unsafe { CGPreflightScreenCaptureAccess() }
}

#[cfg(target_os = "macos")]
pub fn request_permission() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    // SAFETY: shows the system prompt once; returns the current grant.
    unsafe { CGRequestScreenCaptureAccess() }
}

#[cfg(target_os = "windows")]
pub fn has_permission() -> bool {
    true
}

#[cfg(target_os = "windows")]
pub fn request_permission() -> bool {
    true
}
