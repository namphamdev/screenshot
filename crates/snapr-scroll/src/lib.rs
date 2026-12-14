//! Scrolling capture: the user scrolls a region while Snapr grabs it a few times a second, and
//! [`Stitcher`] lines each new frame up with the last one and appends only the rows that
//! scrolled into view. Rows that stay put at the top and bottom of every frame (sticky headers,
//! toolbars, status bars) are found and kept only once.

use image::RgbaImage;

/// Sampled luminance of one row.
type Signature = Vec<u8>;

const SAMPLES: usize = 96;

fn signatures(img: &RgbaImage) -> Vec<Signature> {
    let w = img.width();
    let step = (w as usize / SAMPLES).max(1);
    (0..img.height())
        .map(|y| {
            (0..w as usize).step_by(step).take(SAMPLES).map(|x| {
                let p = img.get_pixel(x as u32, y).0;
                ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8
            }).collect()
        })
        .collect()
}

fn row_diff(a: &Signature, b: &Signature) -> u32 { a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u32).sum() }

/// Rows that are (nearly) the same at the same place in both frames, from the top and bottom.
fn fixed_bands(prev: &[Signature], next: &[Signature]) -> (usize, usize) {
    let h = prev.len();
    let cap = h / 3;
    let same = |i: usize| row_diff(&prev[i], &next[i]) <= SAMPLES as u32;
    let top = (0..cap).take_while(|&i| same(i)).count();
    let bottom = (0..cap).take_while(|&i| same(h - 1 - i)).count();
    (top, bottom)
}

/// How far the content moved up between `prev` and `next`, ignoring `top` and `bottom` fixed
/// rows. `None` when no offset lines the frames up.
fn find_offset(prev: &[Signature], next: &[Signature], top: usize, bottom: usize) -> Option<usize> {
    let h = prev.len();
    let band = h.saturating_sub(top + bottom);
    let min_overlap = (band / 8).max(8);
    let mut best: Option<(usize, f64)> = None;
    for dy in 1..band.saturating_sub(min_overlap) {
        let rows = band - dy;
        let mut total = 0u64;
        let mut informative = 0;
        for r in top..top + rows {
            total += row_diff(&next[r], &prev[r + dy]) as u64;
            // Rows that differ from their neighbour carry information; blank rows match anything.
            if r + 1 < h && row_diff(&next[r], &next[r + 1]) > 0 { informative += 1; }
        }
        if informative < rows / 10 { continue; }
        let score = total as f64 / rows as f64;
        if best.is_none_or(|(_, s)| score < s) { best = Some((dy, score)); }
    }
    // Average per-row error under 1.5 luminance steps per sample counts as a match.
    best.filter(|&(_, s)| s <= SAMPLES as f64 * 1.5).map(|(dy, _)| dy)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Push {
    /// This many new rows were added.
    Appended(u32),
    /// Nothing moved.
    Unchanged,
    /// The frame couldn't be lined up (scrolled too far between grabs, or the content changed).
    NoMatch,
}

pub struct Stitcher {
    out: RgbaImage,
    last: RgbaImage,
    last_sig: Vec<Signature>,
    bottom_fixed: usize,
    max_height: u32,
}

impl Stitcher {
    /// Starts from the first frame. The result is capped at `max_height` pixels.
    pub fn new(first: RgbaImage, max_height: u32) -> Self {
        let last_sig = signatures(&first);
        Self { out: first.clone(), last: first, last_sig, bottom_fixed: 0, max_height }
    }

    pub fn height(&self) -> u32 { self.out.height() }

    pub fn push(&mut self, frame: RgbaImage) -> Push {
        if frame.dimensions() != self.last.dimensions() { return Push::NoMatch; }
        let sig = signatures(&frame);
        let h = sig.len();
        if sig.iter().zip(&self.last_sig).all(|(a, b)| row_diff(a, b) <= SAMPLES as u32 / 2) { return Push::Unchanged; }
        let (top, bottom) = fixed_bands(&self.last_sig, &sig);
        let Some(dy) = find_offset(&self.last_sig, &sig, top, bottom) else { return Push::NoMatch };
        if bottom != self.bottom_fixed {
            // Drop the fixed footer rows the output already holds; they go back on at the end.
            let keep = self.out.height().saturating_sub(bottom.saturating_sub(self.bottom_fixed) as u32);
            self.out = image::imageops::crop_imm(&self.out, 0, 0, self.out.width(), keep).to_image();
            self.bottom_fixed = bottom;
        }
        let from = (h - bottom - dy) as u32;
        let rows = dy as u32;
        let room = self.max_height.saturating_sub(self.out.height());
        let rows = rows.min(room);
        if rows == 0 { return Push::Unchanged; }
        let mut grown = RgbaImage::new(self.out.width(), self.out.height() + rows);
        image::imageops::replace(&mut grown, &self.out, 0, 0);
        let slice = image::imageops::crop_imm(&frame, 0, from, frame.width(), rows).to_image();
        image::imageops::replace(&mut grown, &slice, 0, self.out.height() as i64);
        self.out = grown;
        self.last = frame;
        self.last_sig = sig;
        Push::Appended(rows)
    }

    /// The stitched image, with the fixed footer put back once at the bottom.
    pub fn finish(self) -> RgbaImage {
        if self.bottom_fixed == 0 { return self.out; }
        let f = self.bottom_fixed as u32;
        let footer = image::imageops::crop_imm(&self.last, 0, self.last.height() - f, self.last.width(), f).to_image();
        let mut done = RgbaImage::new(self.out.width(), self.out.height() + f);
        image::imageops::replace(&mut done, &self.out, 0, 0);
        image::imageops::replace(&mut done, &footer, 0, self.out.height() as i64);
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// A tall page of varied rows, so every offset is unambiguous.
    fn page(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let v = ((y * 37 + (y / 7) * 91) % 251) as u8;
            Rgba([v, v.wrapping_add((x / 9) as u8 * 3), (y % 13 * 19) as u8, 255])
        })
    }

    fn window(page: &RgbaImage, top: u32, h: u32) -> RgbaImage { image::imageops::crop_imm(page, 0, top, page.width(), h).to_image() }

    #[test]
    fn stitches_frames_back_into_the_page() {
        let p = page(120, 900);
        let mut s = Stitcher::new(window(&p, 0, 300), 10_000);
        for top in [90, 200, 330, 470, 600] {
            assert!(matches!(s.push(window(&p, top, 300)), Push::Appended(_)), "frame at {top}");
        }
        let out = s.finish();
        assert_eq!(out.height(), 900);
        assert_eq!(out, p);
    }

    #[test]
    fn unchanged_frames_add_nothing() {
        let p = page(80, 400);
        let mut s = Stitcher::new(window(&p, 0, 200), 10_000);
        assert_eq!(s.push(window(&p, 0, 200)), Push::Unchanged);
        assert_eq!(s.height(), 200);
    }

    #[test]
    fn a_sticky_header_and_footer_appear_once() {
        let p = page(100, 800);
        let header = RgbaImage::from_pixel(100, 20, Rgba([10, 200, 10, 255]));
        let footer = RgbaImage::from_pixel(100, 16, Rgba([200, 10, 10, 255]));
        let frame = |top: u32| {
            let mut f = window(&p, top, 240);
            image::imageops::replace(&mut f, &header, 0, 0);
            image::imageops::replace(&mut f, &footer, 0, 224);
            f
        };
        let mut s = Stitcher::new(frame(0), 10_000);
        for top in [80, 160, 240] { assert!(matches!(s.push(frame(top)), Push::Appended(80))); }
        let out = s.finish();
        assert_eq!(out.height(), 240 + 3 * 80);
        assert_eq!(out.get_pixel(5, 5).0, [10, 200, 10, 255]);
        assert_eq!(out.get_pixel(5, out.height() - 2).0, [200, 10, 10, 255]);
        let green_rows = (0..out.height()).filter(|&y| out.get_pixel(50, y).0 == [10, 200, 10, 255]).count();
        assert_eq!(green_rows, 20, "header kept once");
    }

    #[test]
    fn height_cap_is_respected() {
        let p = page(60, 600);
        let mut s = Stitcher::new(window(&p, 0, 200), 260);
        s.push(window(&p, 100, 200));
        assert_eq!(s.finish().height(), 260);
    }
}
