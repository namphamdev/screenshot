//! The renderer: base image → items → spotlight → crop → background.

use image::RgbaImage;
use snapr_core::geom::PixelRect;
use snapr_core::{Point, Rect};
use tiny_skia::{BlendMode, Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::effects;
use crate::item::{ArrowStyle, BackgroundFill, Item, ItemId, Rgba, Shape, TextBox};
use crate::{Document, text};

pub fn counter_radius(width: f32, scale: f32) -> f32 { (11.0 + width * 1.2) * scale }

fn to_pixmap(img: &RgbaImage) -> Pixmap {
    let mut data = img.as_raw().clone();
    for p in data.chunks_exact_mut(4) {
        let a = p[3] as u16;
        if a < 255 {
            for c in &mut p[..3] { *c = ((*c as u16 * a + 127) / 255) as u8; }
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(img.width(), img.height()).expect("non-empty image")).expect("size matches")
}

fn from_pixmap(p: Pixmap) -> RgbaImage {
    let (w, h) = (p.width(), p.height());
    let mut data = p.take();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u16;
        if a > 0 && a < 255 {
            for c in &mut px[..3] { *c = ((*c as u16 * 255 + a / 2) / a).min(255) as u8; }
        }
    }
    RgbaImage::from_raw(w, h, data).expect("size matches")
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c.r, c.g, c.b, c.a));
    p.anti_alias = true;
    p
}

fn stroke(width: f32) -> Stroke {
    Stroke { width: width.max(0.5), line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() }
}

fn skia_rect(r: &Rect) -> Option<tiny_skia::Rect> { tiny_skia::Rect::from_xywh(r.x as f32, r.y as f32, r.w as f32, r.h as f32) }

fn pt(p: Point) -> (f32, f32) { (p.x as f32, p.y as f32) }

/// Arrow head polygon at `tip`, pointing along `dir` (unit), `len` long.
fn head(pb: &mut PathBuilder, tip: (f32, f32), dir: (f32, f32), len: f32) {
    let (nx, ny) = (-dir.1, dir.0);
    let back = (tip.0 - dir.0 * len, tip.1 - dir.1 * len);
    let half = len * 0.55;
    pb.move_to(tip.0, tip.1);
    pb.line_to(back.0 + nx * half, back.1 + ny * half);
    pb.line_to(back.0 - dir.0 * len * -0.12, back.1 - dir.1 * len * -0.12);
    pb.line_to(back.0 - nx * half, back.1 - ny * half);
    pb.close();
}

fn draw_arrow(pm: &mut Pixmap, from: Point, to: Point, style: ArrowStyle, color: Rgba, w: f32) {
    let (a, b) = (pt(from), pt(to));
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 { return; }
    let dir = (dx / len, dy / len);
    let head_len = (w * 3.6 + 6.0).min(len * 0.6);
    let p = paint(color);
    let mut heads = PathBuilder::new();
    head(&mut heads, b, dir, head_len);
    let tail = if style == ArrowStyle::Double {
        head(&mut heads, a, (-dir.0, -dir.1), head_len);
        (a.0 + dir.0 * head_len * 0.8, a.1 + dir.1 * head_len * 0.8)
    } else { a };
    let shaft_end = (b.0 - dir.0 * head_len * 0.8, b.1 - dir.1 * head_len * 0.8);
    if style == ArrowStyle::Tapered {
        let (nx, ny) = (-dir.1, dir.0);
        let (t, e) = (w * 0.15, w * 0.6);
        let mut pb = PathBuilder::new();
        pb.move_to(tail.0 + nx * t, tail.1 + ny * t);
        pb.line_to(shaft_end.0 + nx * e, shaft_end.1 + ny * e);
        pb.line_to(shaft_end.0 - nx * e, shaft_end.1 - ny * e);
        pb.line_to(tail.0 - nx * t, tail.1 - ny * t);
        pb.close();
        if let Some(path) = pb.finish() { pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None); }
    } else {
        let mut pb = PathBuilder::new();
        pb.move_to(tail.0, tail.1);
        pb.line_to(shaft_end.0, shaft_end.1);
        if let Some(path) = pb.finish() { pm.stroke_path(&path, &p, &stroke(w), Transform::identity(), None); }
    }
    if let Some(path) = heads.finish() {
        pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        pm.stroke_path(&path, &p, &Stroke { width: (w * 0.3).max(1.0), line_join: LineJoin::Round, ..Stroke::default() }, Transform::identity(), None);
    }
}

fn polyline(points: &[Point]) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let first = points.first()?;
    pb.move_to(first.x as f32, first.y as f32);
    if points.len() == 1 { pb.line_to(first.x as f32 + 0.01, first.y as f32); }
    // Midpoint quadratic smoothing.
    for w in points.windows(2) {
        let (p, q) = (pt(w[0]), pt(w[1]));
        pb.quad_to(p.0, p.1, (p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
    }
    if let Some(last) = points.last() { pb.line_to(last.x as f32, last.y as f32); }
    pb.finish()
}

/// Blends `color` with coverage into the premultiplied pixmap.
fn plot(pm: &mut Pixmap, x: i32, y: i32, cov: f32, color: Rgba) {
    if x < 0 || y < 0 || x >= pm.width() as i32 || y >= pm.height() as i32 { return; }
    let i = ((y as u32 * pm.width() + x as u32) * 4) as usize;
    let data = pm.data_mut();
    let a = cov.clamp(0.0, 1.0) * color.a as f32 / 255.0;
    let src = [color.r as f32 * a, color.g as f32 * a, color.b as f32 * a, 255.0 * a];
    for c in 0..4 { data[i + c] = (src[c] + data[i + c] as f32 * (1.0 - a)).round().min(255.0) as u8; }
}

fn draw_text(pm: &mut Pixmap, at: Point, s: &str, px: f32, color: Rgba, boxed: TextBox, scale: f32) {
    let (x, y) = (at.x as f32, at.y as f32);
    match boxed {
        TextBox::Filled => {
            let (w, h) = text::measure(s, px);
            let pad = 6.0 * scale;
            if let Some(r) = tiny_skia::Rect::from_xywh(x - pad, y - pad * 0.5, w + 2.0 * pad, h + pad) {
                let radius = (h + pad).min(14.0 * scale) * 0.5;
                if let Some(path) = rounded_rect(r, radius) { pm.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None); }
            }
            let fg = color.contrasting();
            text::rasterize(s, px, x, y, |gx, gy, c| plot(pm, gx, gy, c, fg));
        }
        TextBox::Outline => {
            let o = (px / 14.0).max(1.0).round() as i32;
            let outline = color.contrasting();
            for (ox, oy) in [(-o, 0), (o, 0), (0, -o), (0, o), (-o, -o), (o, o), (-o, o), (o, -o)] {
                text::rasterize(s, px, x + ox as f32, y + oy as f32, |gx, gy, c| plot(pm, gx, gy, c, outline));
            }
            text::rasterize(s, px, x, y, |gx, gy, c| plot(pm, gx, gy, c, color));
        }
        TextBox::Plain => text::rasterize(s, px, x, y, |gx, gy, c| plot(pm, gx, gy, c, color)),
    }
}

fn rounded_rect(r: tiny_skia::Rect, radius: f32) -> Option<tiny_skia::Path> {
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let k = 0.552_284_8 * radius;
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(l + radius, t);
    pb.line_to(rt - radius, t);
    pb.cubic_to(rt - radius + k, t, rt, t + radius - k, rt, t + radius);
    pb.line_to(rt, b - radius);
    pb.cubic_to(rt, b - radius + k, rt - radius + k, b, rt - radius, b);
    pb.line_to(l + radius, b);
    pb.cubic_to(l + radius - k, b, l, b - radius + k, l, b - radius);
    pb.line_to(l, t + radius);
    pb.cubic_to(l, t + radius - k, l + radius - k, t, l + radius, t);
    pb.close();
    pb.finish()
}

/// Runs `f` on a copy of one rectangle of the pixmap and writes it back.
fn with_region(pm: &mut Pixmap, r: &Rect, f: impl FnOnce(&mut RgbaImage, PixelRect)) {
    let Some(pr) = r.to_pixels(pm.width(), pm.height()) else { return };
    let w = pm.width();
    let mut sub = RgbaImage::new(pr.w, pr.h);
    {
        let data = pm.data();
        for y in 0..pr.h {
            let s = (((pr.y + y) * w + pr.x) * 4) as usize;
            let row = &data[s..s + (pr.w * 4) as usize];
            sub.as_mut()[(y * pr.w * 4) as usize..((y + 1) * pr.w * 4) as usize].copy_from_slice(row);
        }
    }
    f(&mut sub, PixelRect { x: 0, y: 0, w: pr.w, h: pr.h });
    let data = pm.data_mut();
    for y in 0..pr.h {
        let s = (((pr.y + y) * w + pr.x) * 4) as usize;
        data[s..s + (pr.w * 4) as usize].copy_from_slice(&sub.as_raw()[(y * pr.w * 4) as usize..((y + 1) * pr.w * 4) as usize]);
    }
}

fn draw_item(pm: &mut Pixmap, item: &Item, scale: f32) {
    let w = item.style.width * scale;
    let c = item.style.color;
    let id = Transform::identity();
    match &item.shape {
        Shape::Arrow { from, to, style } => draw_arrow(pm, *from, *to, *style, c, w),
        Shape::Line { from, to } => {
            let mut pb = PathBuilder::new();
            pb.move_to(from.x as f32, from.y as f32);
            pb.line_to(to.x as f32, to.y as f32);
            if let Some(path) = pb.finish() { pm.stroke_path(&path, &paint(c), &stroke(w), id, None); }
        }
        Shape::Rect { rect, filled } => {
            if let Some(r) = skia_rect(rect) {
                let path = rounded_rect(r, 3.0 * scale).unwrap_or_else(|| PathBuilder::from_rect(r));
                if *filled { pm.fill_path(&path, &paint(c), FillRule::Winding, id, None); }
                else { pm.stroke_path(&path, &paint(c), &Stroke { line_cap: LineCap::Butt, ..stroke(w) }, id, None); }
            }
        }
        Shape::Ellipse { rect, filled } => {
            if let Some(path) = skia_rect(rect).and_then(PathBuilder::from_oval) {
                if *filled { pm.fill_path(&path, &paint(c), FillRule::Winding, id, None); }
                else { pm.stroke_path(&path, &paint(c), &stroke(w), id, None); }
            }
        }
        Shape::Pen { points } => {
            if let Some(path) = polyline(points) { pm.stroke_path(&path, &paint(c), &stroke(w), id, None); }
        }
        Shape::Highlighter { points } => {
            if let Some(path) = polyline(points) {
                let mut p = paint(c.with_alpha(110));
                p.blend_mode = BlendMode::Multiply;
                pm.stroke_path(&path, &p, &Stroke { line_cap: LineCap::Square, ..stroke((w * 4.0).max(14.0 * scale)) }, id, None);
            }
        }
        Shape::Text { at, text, size, boxed } => draw_text(pm, *at, text, size * scale, c, *boxed, scale),
        Shape::Counter { at, n } => {
            let r = counter_radius(item.style.width, scale);
            if let Some(path) = PathBuilder::from_circle(at.x as f32, at.y as f32, r) {
                pm.fill_path(&path, &paint(c), FillRule::Winding, id, None);
                pm.stroke_path(&path, &paint(Rgba::rgb(255, 255, 255)), &stroke(1.5 * scale), id, None);
            }
            let label = n.to_string();
            let px = r * 1.15;
            let (tw, th) = text::measure(&label, px);
            let fg = c.contrasting();
            text::rasterize(&label, px, at.x as f32 - tw / 2.0, at.y as f32 - th / 2.0, |x, y, cv| plot(pm, x, y, cv, fg));
        }
        Shape::Blur { rect } => {
            let radius = ((rect.w.min(rect.h) / 6.0) as u32).clamp(6, 40).max((10.0 * scale) as u32);
            with_region(pm, rect, |img, r| effects::blur(img, r, radius));
        }
        Shape::Pixelate { rect } => {
            let block = ((rect.w.min(rect.h) / 10.0) as u32).clamp((6.0 * scale) as u32, (24.0 * scale) as u32);
            with_region(pm, rect, |img, r| effects::pixelate(img, r, block));
        }
        Shape::Spotlight { .. } => {}
    }
}

pub fn render(doc: &Document, skip: Option<ItemId>) -> RgbaImage {
    let mut pm = to_pixmap(&doc.base);
    let mut holes = Vec::new();
    for item in doc.items.iter().filter(|i| Some(i.id) != skip) {
        if let Shape::Spotlight { rect } = &item.shape {
            if let Some(p) = rect.to_pixels(pm.width(), pm.height()) { holes.push(p); }
        }
    }
    // Spotlights dim first, so arrows and text drawn later stay bright.
    if !holes.is_empty() {
        let w = pm.width();
        for (i, px) in pm.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            if holes.iter().any(|h| x >= h.x && y >= h.y && x < h.x + h.w && y < h.y + h.h) { continue; }
            for c in &mut px[..3] { *c = (*c as f32 * 0.35) as u8; }
        }
    }
    for item in doc.items.iter().filter(|i| Some(i.id) != skip) { draw_item(&mut pm, item, doc.scale); }
    let mut img = from_pixmap(pm);
    if let Some(crop) = doc.crop.and_then(|c| c.to_pixels(img.width(), img.height())) {
        img = image::imageops::crop_imm(&img, crop.x, crop.y, crop.w, crop.h).to_image();
    }
    match &doc.background {
        Some(bg) => apply_background(&img, bg, doc.scale),
        None => img,
    }
}

fn lerp(a: u8, b: u8, t: f32) -> u8 { (a as f32 + (b as f32 - a as f32) * t).round() as u8 }

fn apply_background(img: &RgbaImage, bg: &crate::Background, scale: f32) -> RgbaImage {
    let pad = (bg.padding.max(0.0) * scale).round() as u32;
    let (w, h) = (img.width() + 2 * pad, img.height() + 2 * pad);
    let mut out = RgbaImage::from_fn(w, h, |x, y| match &bg.fill {
        BackgroundFill::Transparent => image::Rgba([0, 0, 0, 0]),
        BackgroundFill::Solid(c) => image::Rgba([c.r, c.g, c.b, c.a]),
        BackgroundFill::Gradient(a, b) => {
            let t = ((x as f32 / w.max(1) as f32) + (y as f32 / h.max(1) as f32)) / 2.0;
            image::Rgba([lerp(a.r, b.r, t), lerp(a.g, b.g, t), lerp(a.b, b.b, t), lerp(a.a, b.a, t)])
        }
    });
    let radius = bg.radius.max(0.0) * scale;
    if bg.shadow && pad > 0 {
        let blur = (18.0 * scale) as u32;
        let mask = effects::shadow_mask(w, h, pad as f32, pad as f32 + 6.0 * scale, img.width() as f32, img.height() as f32, radius, blur);
        let shadow = RgbaImage::from_fn(w, h, |x, y| image::Rgba([0, 0, 0, (mask[(y * w + x) as usize] * 0.4 * 255.0) as u8]));
        effects::composite(&mut out, &shadow, 0, 0, None);
    }
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let round = move |x: u32, y: u32| effects::rounded_coverage(x as f32 + 0.5, y as f32 + 0.5, 0.0, 0.0, iw, ih, radius);
    effects::composite(&mut out, img, pad as i64, pad as i64, Some(&round));
    out
}
