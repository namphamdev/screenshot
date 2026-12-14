//! The annotation document and its renderer.
//!
//! A [`Document`] is the captured image plus a list of [`Item`]s (arrows, shapes, text,
//! counters, blur…), an optional crop and an optional [`Background`]. Item coordinates are in
//! the captured image's pixels, so a document renders the same at any zoom. [`render`] draws it
//! with tiny-skia into straight-alpha RGBA, which is both what the editor shows and what is
//! exported, so the preview and the saved file always match.

mod draw;
mod effects;
mod history;
mod item;
mod text;

pub use history::History;
pub use item::{ArrowStyle, Background, BackgroundFill, Item, ItemId, Rgba, Shape, Style, TextBox};

use image::RgbaImage;
use snapr_core::Rect;
use std::sync::Arc;

/// Gradient presets for the background tool: (name, from, to).
pub const GRADIENTS: [(&str, Rgba, Rgba); 8] = [
    ("Dusk", Rgba::rgb(0x8E, 0x6C, 0xF5), Rgba::rgb(0xF0, 0x6E, 0xA9)),
    ("Ocean", Rgba::rgb(0x23, 0x8B, 0xF2), Rgba::rgb(0x46, 0xD6, 0xC4)),
    ("Sunrise", Rgba::rgb(0xFF, 0x9A, 0x56), Rgba::rgb(0xFF, 0x5E, 0x7E)),
    ("Forest", Rgba::rgb(0x3C, 0xB3, 0x71), Rgba::rgb(0x1F, 0x6F, 0x8B)),
    ("Graphite", Rgba::rgb(0x2B, 0x2F, 0x3A), Rgba::rgb(0x55, 0x5D, 0x70)),
    ("Sand", Rgba::rgb(0xF6, 0xE7, 0xCB), Rgba::rgb(0xE8, 0xC1, 0x9A)),
    ("Mint", Rgba::rgb(0xC6, 0xF7, 0xE2), Rgba::rgb(0x8A, 0xDF, 0xF5)),
    ("Night", Rgba::rgb(0x0F, 0x20, 0x27), Rgba::rgb(0x2C, 0x53, 0x64)),
];

/// The colours offered in the editor's palette.
pub const PALETTE: [Rgba; 8] = [
    Rgba::rgb(0xFF, 0x3B, 0x30),
    Rgba::rgb(0xFF, 0x95, 0x00),
    Rgba::rgb(0xFF, 0xD6, 0x0A),
    Rgba::rgb(0x34, 0xC7, 0x59),
    Rgba::rgb(0x0A, 0x84, 0xFF),
    Rgba::rgb(0xBF, 0x5A, 0xF2),
    Rgba::rgb(0xFF, 0xFF, 0xFF),
    Rgba::rgb(0x1C, 0x1C, 0x1E),
];

#[derive(Clone, Debug)]
pub struct Document {
    /// The captured image, straight-alpha RGBA.
    pub base: Arc<RgbaImage>,
    /// Pixels per logical point of the capture (2.0 on Retina). Stroke widths and font sizes
    /// are in points and are multiplied by this.
    pub scale: f32,
    pub items: Vec<Item>,
    /// Crop in base-image pixels.
    pub crop: Option<Rect>,
    pub background: Option<Background>,
    next_id: ItemId,
}

impl Document {
    pub fn new(base: Arc<RgbaImage>, scale: f32) -> Self {
        Self { base, scale: scale.max(0.25), items: Vec::new(), crop: None, background: None, next_id: 1 }
    }

    pub fn width(&self) -> u32 { self.base.width() }
    pub fn height(&self) -> u32 { self.base.height() }

    /// The visible part of the base image: the crop, or all of it.
    pub fn visible(&self) -> Rect {
        let full = Rect::new(0.0, 0.0, self.width() as f64, self.height() as f64);
        self.crop.and_then(|c| c.intersect(&full)).unwrap_or(full)
    }

    pub fn add(&mut self, shape: Shape, style: Style) -> ItemId {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Item { id, shape, style });
        id
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> { self.items.iter().find(|i| i.id == id) }
    pub fn get_mut(&mut self, id: ItemId) -> Option<&mut Item> { self.items.iter_mut().find(|i| i.id == id) }
    pub fn remove(&mut self, id: ItemId) -> Option<Item> {
        let at = self.items.iter().position(|i| i.id == id)?;
        Some(self.items.remove(at))
    }

    /// The next number for a counter, one past the highest counter so far.
    pub fn next_counter(&self) -> u32 {
        self.items.iter().filter_map(|i| if let Shape::Counter { n, .. } = i.shape { Some(n) } else { None }).max().unwrap_or(0) + 1
    }

    /// The topmost item under `p` (base pixels), within `tolerance` pixels of its outline.
    pub fn hit(&self, p: snapr_core::Point, tolerance: f64) -> Option<ItemId> {
        self.items.iter().rev().find(|i| i.hit(p, tolerance, self.scale)).map(|i| i.id)
    }

    /// Restores items, crop and background from a history snapshot.
    pub fn restore(&mut self, snap: Snapshot) {
        self.items = snap.items;
        self.crop = snap.crop;
        self.background = snap.background;
        self.next_id = self.next_id.max(self.items.iter().map(|i| i.id + 1).max().unwrap_or(1));
    }

    /// Where pixel (0, 0) of [`render`]'s output sits in base-image pixels: the crop's corner
    /// less the background padding. Add it to a point on the rendered image to get a document
    /// point.
    pub fn render_origin(&self) -> snapr_core::Point {
        let (cx, cy) = match self.crop.and_then(|c| c.to_pixels(self.width(), self.height())) {
            Some(p) => (p.x as f64, p.y as f64),
            None => (0.0, 0.0),
        };
        let pad = self.background.as_ref().map_or(0.0, |bg| (bg.padding.max(0.0) * self.scale).round() as f64);
        snapr_core::Point::new(cx - pad, cy - pad)
    }

    pub fn snapshot(&self) -> Snapshot { Snapshot { items: self.items.clone(), crop: self.crop, background: self.background.clone() } }
}

/// The editable part of a document, for undo and redo.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub items: Vec<Item>,
    pub crop: Option<Rect>,
    pub background: Option<Background>,
}

/// Renders the whole document: items, crop, then background.
pub fn render(doc: &Document) -> RgbaImage { draw::render(doc, None) }

/// Renders the document without its crop or background, for the editor while cropping.
pub fn render_uncropped(doc: &Document) -> RgbaImage {
    let mut d = doc.clone();
    d.crop = None;
    d.background = None;
    draw::render(&d, None)
}

/// Renders everything but one item (the one being edited as text, say).
pub fn render_without(doc: &Document, skip: ItemId) -> RgbaImage { draw::render(doc, Some(skip)) }

/// Adds a soft shadow and transparent margin around a window capture.
pub fn window_shadow(img: &RgbaImage, scale: f32) -> RgbaImage { effects::drop_shadow(img, scale) }

#[cfg(test)]
mod tests;
