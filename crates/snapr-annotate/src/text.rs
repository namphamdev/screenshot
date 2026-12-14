//! Text with the bundled Inter font (SIL Open Font License, see assets/fonts).

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use std::sync::OnceLock;

static REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");

fn font() -> &'static FontRef<'static> {
    static FONT: OnceLock<FontRef<'static>> = OnceLock::new();
    FONT.get_or_init(|| FontRef::try_from_slice(REGULAR).expect("bundled font parses"))
}

/// Line height as a multiple of the font size.
const LINE: f32 = 1.25;

/// Width and height in pixels of `text` at `px` pixels, one line per `\n`.
pub fn measure(text: &str, px: f32) -> (f32, f32) {
    let f = font().as_scaled(PxScale::from(px.max(1.0)));
    let mut w: f32 = 0.0;
    let mut lines = 0;
    for line in text.split('\n') {
        lines += 1;
        let mut x = 0.0;
        let mut prev = None;
        for c in line.chars() {
            let g = f.glyph_id(c);
            if let Some(p) = prev { x += f.kern(p, g); }
            x += f.h_advance(g);
            prev = Some(g);
        }
        w = w.max(x);
    }
    (w, lines.max(1) as f32 * px * LINE)
}

/// Calls `plot(x, y, coverage)` for each covered pixel of `text` laid out from `(x0, y0)`
/// (the top-left of the first line).
pub fn rasterize(text: &str, px: f32, x0: f32, y0: f32, mut plot: impl FnMut(i32, i32, f32)) {
    let scaled = font().as_scaled(PxScale::from(px.max(1.0)));
    let ascent = scaled.ascent();
    for (row, line) in text.split('\n').enumerate() {
        let baseline = y0 + row as f32 * px * LINE + (px * LINE - (ascent - scaled.descent())) / 2.0 + ascent;
        let mut x = x0;
        let mut prev = None;
        for c in line.chars() {
            let id = scaled.glyph_id(c);
            if let Some(p) = prev { x += scaled.kern(p, id); }
            let glyph = id.with_scale_and_position(PxScale::from(px), ab_glyph::point(x, baseline));
            x += scaled.h_advance(id);
            prev = Some(id);
            if let Some(outlined) = font().outline_glyph(glyph) {
                let b = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| plot(b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, cov));
            }
        }
    }
}
