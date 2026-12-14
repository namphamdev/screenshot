//! A made-up desktop for platforms without a capture backend.
//!
//! It keeps the Linux CI build and headless previews working end to end:
//! two displays side by side (the left one at 2x), a gradient wallpaper and
//! a few fake windows.

use super::{CaptureError, DisplayInfo, DisplayShot, Result, WindowInfo};
use image::{Rgba, RgbaImage};
use snapr_core::Rect;

fn layout() -> Vec<DisplayInfo> {
    vec![
        DisplayInfo {
            id: 1,
            name: "Built-in Display".into(),
            bounds: Rect::new(0.0, 0.0, 1440.0, 900.0),
            scale: 2.0,
            primary: true,
        },
        DisplayInfo {
            id: 2,
            name: "External Display".into(),
            bounds: Rect::new(1440.0, 0.0, 1920.0, 1080.0),
            scale: 1.0,
            primary: false,
        },
    ]
}

fn fake_windows() -> Vec<WindowInfo> {
    let w = |id, app: &str, title: &str, x, y, width, height, order| WindowInfo {
        id,
        pid: 100 + id,
        app: app.into(),
        title: title.into(),
        bounds: Rect::new(x, y, width, height),
        order,
        focused: order == 0,
    };
    vec![
        w(11, "Notes", "Ideas", 180.0, 140.0, 620.0, 440.0, 0),
        w(12, "Browser", "Release notes", 520.0, 260.0, 760.0, 520.0, 1),
        w(13, "Terminal", "zsh", 1700.0, 200.0, 900.0, 560.0, 2),
    ]
}

pub fn displays() -> Result<Vec<DisplayInfo>> {
    Ok(layout())
}

fn paint(display: &DisplayInfo) -> RgbaImage {
    let s = display.scale;
    let w = (display.bounds.w * s) as u32;
    let h = (display.bounds.h * s) as u32;
    let mut img = RgbaImage::from_fn(w, h, |x, y| {
        let gx = (x as f64 / s + display.bounds.x) / 3360.0;
        let gy = (y as f64 / s + display.bounds.y) / 1080.0;
        let r = (40.0 + 120.0 * gx) as u8;
        let g = (60.0 + 80.0 * gy) as u8;
        let b = (150.0 + 90.0 * (1.0 - gx)) as u8;
        Rgba([r, g, b, 255])
    });
    let mut windows = fake_windows();
    windows.sort_by_key(|w| std::cmp::Reverse(w.order));
    for (i, win) in windows.iter().enumerate() {
        let Some(part) = win.bounds.intersect(&display.bounds) else {
            continue;
        };
        let x0 = ((part.x - display.bounds.x) * s) as u32;
        let y0 = ((part.y - display.bounds.y) * s) as u32;
        let x1 = (((part.x + part.w) - display.bounds.x) * s) as u32;
        let y1 = (((part.y + part.h) - display.bounds.y) * s) as u32;
        let title_bar = ((win.bounds.y + 28.0 - display.bounds.y) * s).max(0.0) as u32;
        let shade = 236 - (i as u8) * 6;
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                let line = (y - y0) % ((22.0 * s) as u32) < (2.0 * s) as u32;
                let c = if y < title_bar {
                    Rgba([210, 212, 218, 255])
                } else if line && x > x0 + (16.0 * s) as u32 && x < x1 - (60.0 * s) as u32 {
                    Rgba([190, 194, 204, 255])
                } else {
                    Rgba([shade, shade, shade + 4, 255])
                };
                img.put_pixel(x, y, c);
            }
        }
    }
    img
}

pub fn capture_all() -> Result<Vec<DisplayShot>> {
    Ok(layout()
        .into_iter()
        .map(|display| DisplayShot {
            image: paint(&display),
            display,
        })
        .collect())
}

pub fn capture_display(id: u32) -> Result<DisplayShot> {
    capture_all()?
        .into_iter()
        .find(|s| s.display.id == id)
        .ok_or(CaptureError::NoDisplay)
}

pub fn windows() -> Result<Vec<WindowInfo>> {
    Ok(fake_windows())
}

pub fn capture_window(id: u32) -> Result<RgbaImage> {
    let win = fake_windows()
        .into_iter()
        .find(|w| w.id == id)
        .ok_or(CaptureError::WindowGone)?;
    let shots = capture_all()?;
    super::compose(&shots, win.bounds).ok_or(CaptureError::NoDisplay)
}

pub fn has_permission() -> bool {
    true
}

pub fn request_permission() -> bool {
    true
}
