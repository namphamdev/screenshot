use super::*;
use image::Rgba as Px;
use snapr_core::Point;

fn doc(w: u32, h: u32) -> Document {
    Document::new(Arc::new(RgbaImage::from_pixel(w, h, Px([255, 255, 255, 255]))), 1.0)
}

fn red() -> Style { Style { color: Rgba::rgb(255, 0, 0), width: 4.0 } }

#[test]
fn rectangle_outline_is_drawn_and_its_inside_is_not() {
    let mut d = doc(100, 100);
    d.add(Shape::Rect { rect: Rect::new(20.0, 20.0, 60.0, 60.0), filled: false }, red());
    let out = render(&d);
    assert_eq!(out.get_pixel(20, 50).0, [255, 0, 0, 255]);
    assert_eq!(out.get_pixel(50, 50).0, [255, 255, 255, 255]);
}

#[test]
fn arrow_reaches_its_tip() {
    let mut d = doc(200, 60);
    d.add(Shape::Arrow { from: Point::new(10.0, 30.0), to: Point::new(190.0, 30.0), style: ArrowStyle::Standard }, red());
    let out = render(&d);
    assert!(out.get_pixel(185, 30).0[1] < 80, "head is red near the tip");
    assert!(out.get_pixel(60, 30).0[1] < 80, "shaft is red");
    assert_eq!(out.get_pixel(60, 5).0, [255, 255, 255, 255]);
}

#[test]
fn text_and_counter_put_ink_on_the_page() {
    let mut d = doc(200, 80);
    d.add(Shape::Text { at: Point::new(10.0, 10.0), text: "Hello".into(), size: 24.0, boxed: TextBox::Plain }, red());
    d.add(Shape::Counter { at: Point::new(170.0, 40.0), n: 3 }, red());
    let out = render(&d);
    let inked = out.pixels().filter(|p| p.0[1] < 128).count();
    assert!(inked > 300, "{inked} red pixels");
    assert_eq!(d.next_counter(), 4);
}

#[test]
fn blur_smooths_a_hard_edge() {
    let mut base = RgbaImage::from_pixel(80, 40, Px([0, 0, 0, 255]));
    for y in 0..40 { for x in 40..80 { base.put_pixel(x, y, Px([255, 255, 255, 255])); } }
    let mut d = Document::new(Arc::new(base), 1.0);
    d.add(Shape::Blur { rect: Rect::new(0.0, 0.0, 80.0, 40.0) }, red());
    let out = render(&d);
    let mid = out.get_pixel(40, 20).0[0];
    assert!(mid > 40 && mid < 215, "edge is soft: {mid}");
}

#[test]
fn pixelate_makes_blocks() {
    let base = RgbaImage::from_fn(60, 60, |x, y| Px([(x * 4) as u8, (y * 4) as u8, 0, 255]));
    let mut d = Document::new(Arc::new(base), 1.0);
    d.add(Shape::Pixelate { rect: Rect::new(0.0, 0.0, 60.0, 60.0) }, red());
    let out = render(&d);
    assert_eq!(out.get_pixel(0, 0), out.get_pixel(5, 5));
}

#[test]
fn spotlight_dims_outside_only() {
    let mut d = doc(100, 100);
    d.add(Shape::Spotlight { rect: Rect::new(25.0, 25.0, 50.0, 50.0) }, red());
    let out = render(&d);
    assert_eq!(out.get_pixel(50, 50).0, [255, 255, 255, 255]);
    assert!(out.get_pixel(5, 5).0[0] < 120);
}

#[test]
fn crop_then_background_sizes_the_output() {
    let mut d = doc(100, 80);
    d.crop = Some(Rect::new(10.0, 10.0, 50.0, 40.0));
    assert_eq!(render(&d).dimensions(), (50, 40));
    d.background = Some(Background { padding: 20.0, ..Background::default() });
    let out = render(&d);
    assert_eq!(out.dimensions(), (90, 80));
    assert_eq!(out.get_pixel(45, 40).0, [255, 255, 255, 255], "image in the middle");
    assert_eq!(out.get_pixel(1, 1).0[3], 255, "gradient corner is opaque");
}

#[test]
fn rounded_corners_are_cut() {
    let mut d = doc(100, 100);
    d.background = Some(Background { fill: BackgroundFill::Transparent, padding: 10.0, radius: 20.0, shadow: false });
    let out = render(&d);
    assert_eq!(out.get_pixel(10, 10).0[3], 0, "corner pixel is cut away");
    assert_eq!(out.get_pixel(60, 60).0[3], 255);
}

#[test]
fn hit_testing_finds_the_topmost_item_and_moves_it() {
    let mut d = doc(200, 200);
    let a = d.add(Shape::Rect { rect: Rect::new(10.0, 10.0, 100.0, 100.0), filled: true }, red());
    let b = d.add(Shape::Line { from: Point::new(0.0, 50.0), to: Point::new(200.0, 50.0) }, red());
    assert_eq!(d.hit(Point::new(50.0, 51.0), 2.0), Some(b));
    assert_eq!(d.hit(Point::new(50.0, 80.0), 2.0), Some(a));
    assert_eq!(d.hit(Point::new(150.0, 150.0), 2.0), None);
    d.get_mut(a).unwrap().translate(50.0, 50.0);
    assert_eq!(d.hit(Point::new(150.0, 150.0), 2.0), Some(a));
}

#[test]
fn undo_and_redo_restore_items() {
    let mut d = doc(50, 50);
    let mut h = History::default();
    h.record(&d);
    d.add(Shape::Counter { at: Point::new(10.0, 10.0), n: 1 }, red());
    h.record(&d);
    d.crop = Some(Rect::new(0.0, 0.0, 20.0, 20.0));
    assert!(h.undo(&mut d));
    assert_eq!((d.items.len(), d.crop), (1, None));
    assert!(h.undo(&mut d));
    assert!(d.items.is_empty());
    assert!(h.redo(&mut d));
    assert_eq!(d.items.len(), 1);
}

#[test]
fn window_shadow_adds_a_transparent_margin() {
    let img = RgbaImage::from_pixel(40, 30, Px([10, 20, 30, 255]));
    let out = window_shadow(&img, 1.0);
    assert_eq!(out.dimensions(), (96, 86));
    assert_eq!(out.get_pixel(0, 0).0[3], 0);
    assert_eq!(out.get_pixel(48, 43).0, [10, 20, 30, 255]);
}

#[test]
fn render_origin_accounts_for_crop_and_padding() {
    let base = std::sync::Arc::new(image::RgbaImage::new(100, 80));
    let mut doc = Document::new(base, 2.0);
    assert_eq!(doc.render_origin(), snapr_core::Point::new(0.0, 0.0));
    doc.crop = Some(snapr_core::Rect::new(10.0, 20.0, 50.0, 40.0));
    doc.background = Some(Background { padding: 8.0, ..Background::default() });
    assert_eq!(doc.render_origin(), snapr_core::Point::new(-6.0, 4.0));
    let out = render(&doc);
    assert_eq!((out.width(), out.height()), (50 + 32, 40 + 32));
}
