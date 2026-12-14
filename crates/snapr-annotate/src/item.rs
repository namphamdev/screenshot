use serde::{Deserialize, Serialize};
use snapr_core::{Point, Rect};

pub type ItemId = u64;

/// Straight-alpha sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self { Self { r, g, b, a: 255 } }
    pub const fn with_alpha(self, a: u8) -> Self { Self { a, ..self } }
    /// Black or white, whichever reads better on this colour.
    pub fn contrasting(self) -> Rgba {
        let l = 0.299 * self.r as f32 + 0.587 * self.g as f32 + 0.114 * self.b as f32;
        if l > 160.0 { Rgba::rgb(0x1C, 0x1C, 0x1E) } else { Rgba::rgb(0xFF, 0xFF, 0xFF) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum ArrowStyle {
    #[default]
    Standard,
    /// A tapered arrow, thin at the tail.
    Tapered,
    /// Heads at both ends.
    Double,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TextBox {
    #[default]
    Plain,
    /// White outline around the letters.
    Outline,
    /// A rounded pill filled with the colour, text in a contrasting colour.
    Filled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Arrow { from: Point, to: Point, style: ArrowStyle },
    Line { from: Point, to: Point },
    Rect { rect: Rect, filled: bool },
    Ellipse { rect: Rect, filled: bool },
    Pen { points: Vec<Point> },
    Highlighter { points: Vec<Point> },
    /// `size` is the font size in points.
    Text { at: Point, text: String, size: f32, boxed: TextBox },
    Counter { at: Point, n: u32 },
    Blur { rect: Rect },
    Pixelate { rect: Rect },
    /// Dims everything outside the rectangle.
    Spotlight { rect: Rect },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Style {
    pub color: Rgba,
    /// Stroke width in points.
    pub width: f32,
}

impl Default for Style {
    fn default() -> Self { Self { color: crate::PALETTE[0], width: 4.0 } }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub shape: Shape,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BackgroundFill {
    Transparent,
    Solid(Rgba),
    /// Diagonal gradient from top-left to bottom-right.
    Gradient(Rgba, Rgba),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Background {
    pub fill: BackgroundFill,
    /// Space around the image, in points.
    pub padding: f32,
    /// Corner radius of the image, in points.
    pub radius: f32,
    pub shadow: bool,
}

impl Default for Background {
    fn default() -> Self {
        let (_, a, b) = crate::GRADIENTS[0];
        Self { fill: BackgroundFill::Gradient(a, b), padding: 48.0, radius: 10.0, shadow: true }
    }
}

fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) };
    let (cx, cy) = (a.x + t * dx, a.y + t * dy);
    ((p.x - cx).powi(2) + (p.y - cy).powi(2)).sqrt()
}

fn points_bounds(points: &[Point]) -> Rect {
    let mut r: Option<Rect> = None;
    for p in points {
        let pr = Rect::new(p.x, p.y, 0.0, 0.0);
        r = Some(match r { None => pr, Some(r) => r.union(&pr) });
    }
    r.unwrap_or_default()
}

impl Item {
    /// Bounds in base pixels, including half the stroke.
    pub fn bounds(&self, scale: f32) -> Rect {
        let half = (self.style.width * scale) as f64;
        let r = match &self.shape {
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } => Rect::from_corners(*from, *to),
            Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Blur { rect } | Shape::Pixelate { rect } | Shape::Spotlight { rect } => *rect,
            Shape::Pen { points } | Shape::Highlighter { points } => points_bounds(points),
            Shape::Text { at, text, size, .. } => {
                let (w, h) = crate::text::measure(text, size * scale);
                Rect::new(at.x, at.y, w as f64, h as f64)
            }
            Shape::Counter { at, .. } => {
                let r = crate::draw::counter_radius(self.style.width, scale) as f64;
                Rect::new(at.x - r, at.y - r, 2.0 * r, 2.0 * r)
            }
        };
        r.inset(-half)
    }

    pub fn hit(&self, p: Point, tol: f64, scale: f32) -> bool {
        let stroke = (self.style.width * scale) as f64 / 2.0 + tol;
        match &self.shape {
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } => dist_to_segment(p, *from, *to) <= stroke,
            Shape::Pen { points } | Shape::Highlighter { points } => {
                let extra = if matches!(self.shape, Shape::Highlighter { .. }) { stroke * 3.0 } else { stroke };
                points.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) <= extra)
                    || points.first().is_some_and(|q| dist_to_segment(p, *q, *q) <= extra)
            }
            Shape::Rect { rect, filled } => {
                if *filled { rect.inset(-stroke).contains(p) } else {
                    rect.inset(-stroke).contains(p) && !rect.inset(stroke).contains(p)
                }
            }
            Shape::Ellipse { rect, filled } => {
                let c = rect.center();
                let (rx, ry) = (rect.w / 2.0, rect.h / 2.0);
                if rx <= 0.0 || ry <= 0.0 { return false; }
                let d = (((p.x - c.x) / rx).powi(2) + ((p.y - c.y) / ry).powi(2)).sqrt();
                let band = stroke / rx.min(ry);
                if *filled { d <= 1.0 + band } else { (d - 1.0).abs() <= band }
            }
            Shape::Text { .. } | Shape::Counter { .. } | Shape::Blur { .. } | Shape::Pixelate { .. } | Shape::Spotlight { .. } => {
                self.bounds(scale).inset(-tol).contains(p)
            }
        }
    }

    pub fn translate(&mut self, dx: f64, dy: f64) {
        let mv = |p: &mut Point| { p.x += dx; p.y += dy; };
        match &mut self.shape {
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } => { mv(from); mv(to); }
            Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Blur { rect } | Shape::Pixelate { rect } | Shape::Spotlight { rect } => {
                *rect = rect.translate(dx, dy);
            }
            Shape::Pen { points } | Shape::Highlighter { points } => points.iter_mut().for_each(mv),
            Shape::Text { at, .. } | Shape::Counter { at, .. } => mv(at),
        }
    }

    /// Whether the shape is too small to keep (a click without a drag).
    pub fn is_degenerate(&self) -> bool {
        match &self.shape {
            Shape::Arrow { from, to, .. } | Shape::Line { from, to } => (from.x - to.x).hypot(from.y - to.y) < 3.0,
            Shape::Rect { rect, .. } | Shape::Ellipse { rect, .. } | Shape::Blur { rect } | Shape::Pixelate { rect } | Shape::Spotlight { rect } => rect.w < 3.0 || rect.h < 3.0,
            Shape::Pen { points } | Shape::Highlighter { points } => points.is_empty(),
            Shape::Text { text, .. } => text.trim().is_empty(),
            Shape::Counter { .. } => false,
        }
    }
}
