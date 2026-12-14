//! Pixel effects: blur, pixelate, dimming and drop shadows, on straight-alpha RGBA buffers.

use image::RgbaImage;
use snapr_core::geom::PixelRect;

/// One horizontal then one vertical box-blur pass over `buf` (`w`×`h`, 4 channels).
fn box_blur(buf: &mut [f32], w: usize, h: usize, r: usize) {
    if r == 0 || w == 0 || h == 0 { return; }
    let mut tmp = vec![0f32; buf.len()];
    let norm = 1.0 / (2 * r + 1) as f32;
    for y in 0..h {
        for c in 0..4 {
            let at = |x: isize| buf[(y * w + x.clamp(0, w as isize - 1) as usize) * 4 + c];
            let mut acc: f32 = (-(r as isize)..=r as isize).map(at).sum();
            for x in 0..w {
                tmp[(y * w + x) * 4 + c] = acc * norm;
                acc += at(x as isize + r as isize + 1) - at(x as isize - r as isize);
            }
        }
    }
    for x in 0..w {
        for c in 0..4 {
            let at = |y: isize| tmp[(y.clamp(0, h as isize - 1) as usize * w + x) * 4 + c];
            let mut acc: f32 = (-(r as isize)..=r as isize).map(at).sum();
            for y in 0..h {
                buf[(y * w + x) * 4 + c] = acc * norm;
                acc += at(y as isize + r as isize + 1) - at(y as isize - r as isize);
            }
        }
    }
}

/// Approximately Gaussian blur of a rectangle of `img`, in place. Three box passes.
pub fn blur(img: &mut RgbaImage, r: PixelRect, radius: u32) {
    let (w, h) = (r.w as usize, r.h as usize);
    let mut buf: Vec<f32> = Vec::with_capacity(w * h * 4);
    for y in 0..r.h {
        for x in 0..r.w {
            let p = img.get_pixel(r.x + x, r.y + y).0;
            buf.extend(p.iter().map(|&v| v as f32));
        }
    }
    let pass = (radius as usize / 2).max(1);
    for _ in 0..3 { box_blur(&mut buf, w, h, pass); }
    for y in 0..r.h {
        for x in 0..r.w {
            let i = ((y * r.w + x) * 4) as usize;
            img.put_pixel(r.x + x, r.y + y, image::Rgba([buf[i] as u8, buf[i + 1] as u8, buf[i + 2] as u8, buf[i + 3] as u8]));
        }
    }
}

/// Replaces each `block`×`block` cell of the rectangle with its average colour.
pub fn pixelate(img: &mut RgbaImage, r: PixelRect, block: u32) {
    let block = block.max(2);
    let mut by = r.y;
    while by < r.y + r.h {
        let bh = block.min(r.y + r.h - by);
        let mut bx = r.x;
        while bx < r.x + r.w {
            let bw = block.min(r.x + r.w - bx);
            let mut sum = [0u64; 4];
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let p = img.get_pixel(x, y).0;
                    for c in 0..4 { sum[c] += p[c] as u64; }
                }
            }
            let n = (bw * bh) as u64;
            let avg = image::Rgba([(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, (sum[3] / n) as u8]);
            for y in by..by + bh {
                for x in bx..bx + bw { img.put_pixel(x, y, avg); }
            }
            bx += bw;
        }
        by += bh;
    }
}

/// An alpha mask the size of `w`×`h`: a rounded rectangle at `(x, y, rw, rh)` with radius
/// `radius`, blurred by `blur` pixels. Used for shadows.
pub fn shadow_mask(w: u32, h: u32, x: f32, y: f32, rw: f32, rh: f32, radius: f32, blur: u32) -> Vec<f32> {
    let mut buf = vec![0f32; (w * h * 4) as usize];
    for py in 0..h {
        for px in 0..w {
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            let inside = rounded_coverage(fx, fy, x, y, rw, rh, radius);
            buf[((py * w + px) * 4 + 3) as usize] = inside;
        }
    }
    let pass = (blur as usize / 2).max(1);
    for _ in 0..3 { box_blur(&mut buf, w as usize, h as usize, pass); }
    buf.chunks(4).map(|p| p[3]).collect()
}

/// Coverage (0–1) of the pixel centred at `(fx, fy)` by a rounded rectangle.
pub fn rounded_coverage(fx: f32, fy: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let cx = fx.clamp(x + r, x + w - r);
    let cy = fy.clamp(y + r, y + h - r);
    let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
    if r == 0.0 {
        let inside_x = (fx - x).min(x + w - fx) + 0.5;
        let inside_y = (fy - y).min(y + h - fy) + 0.5;
        return inside_x.min(inside_y).clamp(0.0, 1.0);
    }
    (r - d + 0.5).clamp(0.0, 1.0)
}

/// Pastes `src` over `dst` at `(ox, oy)` with source-over blending (straight alpha).
pub fn composite(dst: &mut RgbaImage, src: &RgbaImage, ox: i64, oy: i64, mask: Option<&dyn Fn(u32, u32) -> f32>) {
    for (x, y, s) in src.enumerate_pixels() {
        let (dx, dy) = (ox + x as i64, oy + y as i64);
        if dx < 0 || dy < 0 || dx >= dst.width() as i64 || dy >= dst.height() as i64 { continue; }
        let cov = mask.map_or(1.0, |m| m(x, y));
        let sa = s.0[3] as f32 / 255.0 * cov;
        if sa <= 0.0 { continue; }
        let d = dst.get_pixel_mut(dx as u32, dy as u32);
        let da = d.0[3] as f32 / 255.0;
        let oa = sa + da * (1.0 - sa);
        for c in 0..3 {
            let sc = s.0[c] as f32 / 255.0;
            let dc = d.0[c] as f32 / 255.0;
            d.0[c] = if oa > 0.0 { (((sc * sa + dc * da * (1.0 - sa)) / oa) * 255.0).round() as u8 } else { 0 };
        }
        d.0[3] = (oa * 255.0).round() as u8;
    }
}

/// A window capture on a transparent canvas with a soft shadow beneath it.
pub fn drop_shadow(img: &RgbaImage, scale: f32) -> RgbaImage {
    let margin = (28.0 * scale).round() as u32;
    let blur = (22.0 * scale).round() as u32;
    let offset = (8.0 * scale).round();
    let (w, h) = (img.width() + 2 * margin, img.height() + 2 * margin);
    let mask = shadow_mask(w, h, margin as f32, margin as f32 + offset, img.width() as f32, img.height() as f32, 10.0 * scale, blur);
    let mut out = RgbaImage::from_fn(w, h, |x, y| image::Rgba([0, 0, 0, (mask[(y * w + x) as usize] * 0.45 * 255.0) as u8]));
    composite(&mut out, img, margin as i64, margin as i64, None);
    out
}
