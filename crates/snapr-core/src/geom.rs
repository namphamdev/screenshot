//! Rectangles in one coordinate space at a time. Snapr keeps three spaces apart:
//!
//! * **native**: the OS's global desktop space (macOS: CoreGraphics points, top-left origin;
//!   Windows: virtual-desktop pixels). Window bounds and display origins live here.
//! * **local**: logical points inside one display's picker overlay, origin at its top-left.
//! * **pixel**: pixels of one captured display image.
//!
//! [`Mapping`] converts between them for one display.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self { Self { x, y } }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self { Self { x, y, w, h } }

    /// The rectangle spanned by two corners, in any order.
    pub fn from_corners(a: Point, b: Point) -> Self {
        Self { x: a.x.min(b.x), y: a.y.min(b.y), w: (a.x - b.x).abs(), h: (a.y - b.y).abs() }
    }

    /// Like [`Rect::from_corners`], but square (Shift held), growing from `a` towards `b`.
    pub fn square_from(a: Point, b: Point) -> Self {
        let side = (b.x - a.x).abs().max((b.y - a.y).abs());
        let x = if b.x < a.x { a.x - side } else { a.x };
        let y = if b.y < a.y { a.y - side } else { a.y };
        Self { x, y, w: side, h: side }
    }

    pub fn right(&self) -> f64 { self.x + self.w }
    pub fn bottom(&self) -> f64 { self.y + self.h }
    pub fn center(&self) -> Point { Point::new(self.x + self.w / 2.0, self.y + self.h / 2.0) }
    pub fn is_empty(&self) -> bool { self.w <= 0.0 || self.h <= 0.0 }
    pub fn area(&self) -> f64 { if self.is_empty() { 0.0 } else { self.w * self.h } }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
    }

    pub fn union(&self, o: &Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }

    pub fn translate(&self, dx: f64, dy: f64) -> Rect { Rect::new(self.x + dx, self.y + dy, self.w, self.h) }

    pub fn scale(&self, k: f64) -> Rect { Rect::new(self.x * k, self.y * k, self.w * k, self.h * k) }

    pub fn inset(&self, d: f64) -> Rect { Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0)) }

    /// Moves (never resizes, unless it is larger) the rectangle so it lies inside `bounds`.
    pub fn clamp_within(&self, bounds: &Rect) -> Rect {
        let w = self.w.min(bounds.w);
        let h = self.h.min(bounds.h);
        let x = self.x.clamp(bounds.x, bounds.right() - w);
        let y = self.y.clamp(bounds.y, bounds.bottom() - h);
        Rect::new(x, y, w, h)
    }

    /// Integer pixel rectangle covering this one, clamped to `0..max_w` × `0..max_h`.
    pub fn to_pixels(&self, max_w: u32, max_h: u32) -> Option<PixelRect> {
        let x0 = self.x.floor().max(0.0) as i64;
        let y0 = self.y.floor().max(0.0) as i64;
        let x1 = (self.right().ceil() as i64).min(max_w as i64);
        let y1 = (self.bottom().ceil() as i64).min(max_h as i64);
        (x1 > x0 && y1 > y0).then(|| PixelRect { x: x0 as u32, y: y0 as u32, w: (x1 - x0) as u32, h: (y1 - y0) as u32 })
    }
}

/// A rectangle of whole pixels inside one image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PixelRect {
    pub fn to_rect(&self) -> Rect { Rect::new(self.x as f64, self.y as f64, self.w as f64, self.h as f64) }
}

/// Converts between one display's native, local and pixel spaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    /// The display's bounds in the native global space.
    pub native: Rect,
    /// The display's size in logical points (what its full-screen overlay lays out in).
    pub logical: (f64, f64),
    /// The captured image's size in pixels.
    pub pixels: (u32, u32),
}

impl Mapping {
    fn native_per_local(&self) -> (f64, f64) { (self.native.w / self.logical.0, self.native.h / self.logical.1) }
    fn pixels_per_local(&self) -> (f64, f64) { (self.pixels.0 as f64 / self.logical.0, self.pixels.1 as f64 / self.logical.1) }

    /// The scale between image pixels and logical points (2.0 on a Retina display).
    pub fn pixel_scale(&self) -> f64 { self.pixels_per_local().0 }

    pub fn native_to_local(&self, r: &Rect) -> Rect {
        let (kx, ky) = self.native_per_local();
        Rect::new((r.x - self.native.x) / kx, (r.y - self.native.y) / ky, r.w / kx, r.h / ky)
    }

    pub fn local_to_native(&self, r: &Rect) -> Rect {
        let (kx, ky) = self.native_per_local();
        Rect::new(self.native.x + r.x * kx, self.native.y + r.y * ky, r.w * kx, r.h * ky)
    }

    pub fn local_to_pixels(&self, r: &Rect) -> Rect {
        let (kx, ky) = self.pixels_per_local();
        Rect::new(r.x * kx, r.y * ky, r.w * kx, r.h * ky)
    }

    pub fn pixels_to_local(&self, r: &Rect) -> Rect {
        let (kx, ky) = self.pixels_per_local();
        Rect::new(r.x / kx, r.y / ky, r.w / kx, r.h / ky)
    }

    pub fn local_bounds(&self) -> Rect { Rect::new(0.0, 0.0, self.logical.0, self.logical.1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_in_any_order_make_the_same_rect() {
        let a = Rect::from_corners(Point::new(10.0, 40.0), Point::new(30.0, 20.0));
        assert_eq!(a, Rect::new(10.0, 20.0, 20.0, 20.0));
    }

    #[test]
    fn square_grows_towards_the_pointer() {
        let r = Rect::square_from(Point::new(100.0, 100.0), Point::new(60.0, 130.0));
        assert_eq!(r, Rect::new(60.0, 100.0, 40.0, 40.0));
    }

    #[test]
    fn intersect_and_union() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert_eq!(a.intersect(&b), Some(Rect::new(5.0, 5.0, 5.0, 5.0)));
        assert_eq!(a.union(&b), Rect::new(0.0, 0.0, 15.0, 15.0));
        assert_eq!(a.intersect(&Rect::new(20.0, 0.0, 1.0, 1.0)), None);
    }

    #[test]
    fn pixels_round_outwards_and_clamp() {
        let r = Rect::new(-2.5, 1.2, 10.0, 200.0);
        assert_eq!(r.to_pixels(100, 100), Some(PixelRect { x: 0, y: 1, w: 8, h: 99 }));
    }

    #[test]
    fn retina_mac_display_maps_points_to_twice_the_pixels() {
        // macOS: native space is points, so native == local size; the image is 2x.
        let m = Mapping { native: Rect::new(1440.0, 0.0, 1440.0, 900.0), logical: (1440.0, 900.0), pixels: (2880, 1800) };
        let local = m.native_to_local(&Rect::new(1540.0, 100.0, 200.0, 100.0));
        assert_eq!(local, Rect::new(100.0, 100.0, 200.0, 100.0));
        assert_eq!(m.local_to_pixels(&local), Rect::new(200.0, 200.0, 400.0, 200.0));
        assert_eq!(m.pixel_scale(), 2.0);
    }

    #[test]
    fn windows_150_percent_display_maps_desktop_pixels_to_points() {
        // Windows: native space is desktop pixels, the overlay lays out in points (px / 1.5).
        let m = Mapping { native: Rect::new(-2880.0, 0.0, 2880.0, 1620.0), logical: (1920.0, 1080.0), pixels: (2880, 1620) };
        let local = m.native_to_local(&Rect::new(-2580.0, 150.0, 300.0, 150.0));
        assert_eq!(local, Rect::new(200.0, 100.0, 200.0, 100.0));
        assert_eq!(m.local_to_native(&local), Rect::new(-2580.0, 150.0, 300.0, 150.0));
        assert_eq!(m.local_to_pixels(&local), Rect::new(300.0, 150.0, 300.0, 150.0));
    }

    #[test]
    fn clamp_keeps_size_when_it_fits() {
        let b = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(Rect::new(90.0, -5.0, 20.0, 20.0).clamp_within(&b), Rect::new(80.0, 0.0, 20.0, 20.0));
    }
}
