use super::*;

fn shot(x: f64, w: f64, scale: f64, value: u8) -> DisplayShot {
    let bounds = Rect::new(x, 0.0, w, 100.0);
    DisplayShot {
        display: DisplayInfo {
            id: x as u32,
            name: String::new(),
            bounds,
            scale,
            primary: x == 0.0,
        },
        image: RgbaImage::from_pixel(
            (w * scale) as u32,
            (100.0 * scale) as u32,
            image::Rgba([value, 0, 0, 255]),
        ),
    }
}

#[test]
fn crop_uses_pixel_scale() {
    let s = shot(0.0, 200.0, 2.0, 9);
    let img = s.crop_native(Rect::new(10.0, 10.0, 50.0, 20.0)).unwrap();
    assert_eq!((img.width(), img.height()), (100, 40));
}

#[test]
fn crop_clips_to_display() {
    let s = shot(0.0, 200.0, 1.0, 9);
    let img = s.crop_native(Rect::new(150.0, 50.0, 100.0, 100.0)).unwrap();
    assert_eq!((img.width(), img.height()), (50, 50));
    assert!(s.crop_native(Rect::new(300.0, 0.0, 10.0, 10.0)).is_none());
}

#[test]
fn compose_spans_displays_at_highest_density() {
    let shots = [shot(0.0, 100.0, 2.0, 10), shot(100.0, 100.0, 1.0, 20)];
    let img = compose(&shots, Rect::new(50.0, 0.0, 100.0, 50.0)).unwrap();
    assert_eq!((img.width(), img.height()), (200, 100));
    assert_eq!(img.get_pixel(10, 10).0[0], 10);
    assert_eq!(img.get_pixel(190, 10).0[0], 20);
}

#[test]
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn synthetic_backend_works() {
    let shots = capture_all().unwrap();
    assert!(!shots.is_empty());
    let wins = windows().unwrap();
    assert!(!wins.is_empty());
    let img = capture_window(wins[0].id).unwrap();
    assert!(img.width() > 0);
}
