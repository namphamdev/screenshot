//! Pinned screenshots: a capture floating above every window. Drag to move, hover for the
//! controls, Esc or the close button to unpin.

use std::sync::Arc;

use image::RgbaImage;
use rune::tok::radius;
use rune::{
    Color, Cx, DisplayTarget, El, Key, KeyEvent, KeyPolicy, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, Pixels, SurfaceFit, Tx, el, icon, row, text,
};
use snapr_core::Rect;

use crate::app::{self, main_do};
use crate::{icons, ui};

pub struct Pin {
    px: Pixels,
    image: Arc<RgbaImage>,
    scale: f32,
    /// Size at 100 %, in points.
    base: (f32, f32),
    zoom: f32,
    opacity: f32,
    hovered: bool,
    handle: Option<OverlayHandle<Pin>>,
}

impl Pin {
    fn size(&self) -> (f32, f32) { (self.base.0 * self.zoom, self.base.1 * self.zoom) }
    fn apply_size(&self) {
        if let Some(h) = &self.handle {
            h.resize(self.size());
        }
    }
}

/// Pins an image. `at` is where it was captured, in native coordinates, so it can float right
/// over the spot it came from.
pub fn open(image: Arc<RgbaImage>, scale: f32, at: Option<Rect>) {
    let Some(app) = app::app() else { return };
    let scale = scale.max(0.5);
    let mut base = (image.width() as f32 / scale, image.height() as f32 / scale);
    // Keep giant captures on screen.
    let fit = (900.0 / base.0).min(700.0 / base.1).min(1.0);
    base = (base.0 * fit, base.1 * fit);
    let placement = match at {
        Some(r) if cfg!(target_os = "macos") && fit >= 1.0 => {
            OverlayPlacement::Rect { x: r.x as f32, y: r.y as f32, width: base.0, height: base.1 }
        }
        _ => OverlayPlacement::AtPointer { offset: (-base.0 / 2.0, -base.1 / 2.0) },
    };
    let display = if matches!(placement, OverlayPlacement::Rect { .. }) { DisplayTarget::Primary } else { DisplayTarget::UnderPointer };
    let px = ui::pixels(&image);
    let handle = app.overlay(move || {
        let spec = OverlaySpec::new("snapr-pin", base, view)
            .options(OverlayOptions {
                placement: Some(placement),
                display,
                level: OverlayLevel::Status,
                exclude_from_capture: false,
                keys: KeyPolicy::OnDemand,
                input: OverlayInput::All,
                ..Default::default()
            })
            .on_key(on_key);
        (spec, Pin { px, image, scale, base, zoom: 1.0, opacity: 1.0, hovered: false, handle: None })
    });
    let me = handle.clone();
    handle.update(move |p, _| p.handle = Some(me));
    handle.show();
}

fn on_key(p: &mut Pin, ev: &KeyEvent, _: &mut Tx) -> bool {
    match &ev.key {
        Key::Escape => close(p),
        Key::Command('c') => copy(p),
        Key::Text(t) if t == "+" || t == "=" => zoom(p, 1.25),
        Key::Text(t) if t == "-" => zoom(p, 0.8),
        Key::Text(t) if t == "0" => {
            p.zoom = 1.0;
            p.apply_size();
        }
        _ => return false,
    }
    true
}

fn close(p: &mut Pin) {
    if let Some(h) = &p.handle {
        h.close();
    }
}

fn copy(p: &mut Pin) {
    let img = p.image.clone();
    std::thread::spawn(move || {
        let msg = match app::copy_image(&img) {
            Ok(()) => "Copied to the clipboard".to_owned(),
            Err(e) => format!("Couldn't copy: {e}"),
        };
        main_do(move |m, _| m.toast(msg));
    });
}

fn zoom(p: &mut Pin, k: f32) {
    p.zoom = (p.zoom * k).clamp(0.2, 4.0);
    p.apply_size();
}

pub(crate) fn view(p: &Pin, cx: &mut Cx<Pin>) -> El {
    let (w, h) = cx.window_size();
    let hud = ui::hud();
    let mut root = el()
        .key("pin")
        .w(w)
        .h(h)
        .radius(radius::SM)
        .clip_rounded(radius::SM)
        .opacity(p.opacity)
        .border(1.0, Color::srgba(0xFF_FF_FF_33))
        .child(el().key("img").w(w).h(h).pixels_fit(&p.px, SurfaceFit::Stretch))
        .window_drag()
        .on_hover_change(|p: &mut Pin, inside: bool, _: &mut Tx| p.hovered = inside)
        .on_double_press(|p: &mut Pin, _: &mut Tx| {
            app::edit(p.image.clone(), p.scale, None);
            close(p);
        });
    if p.hovered {
        let btn = |key: &'static str, glyph: &'static rune::Icon, tip: &str| {
            el().key(key).role("button").label(tip).size(24.0, 24.0).center().radius(12.0)
                .fill(Color::srgba(0x1A_1B_20_E6)).hover(Color::srgba(0x33_35_3D_F2))
                .child(icon(glyph, 13.0).color(Color::WHITE))
        };
        root = root
            .child(btn("unpin", &icons::CLOSE, "Unpin").absolute(6.0, 6.0).on_press(|p: &mut Pin, _: &mut Tx| close(p)))
            .child(
                row().key("pin-tools").absolute((w - 166.0).max(4.0) / 2.0, (h - 32.0).max(2.0)).h(28.0).px(4.0).gap(2.0).center()
                    .radius(14.0).fill(Color::srgba(0x1A_1B_20_E6))
                    .child(btn("zoom-out", &icons::MINUS, "Smaller").on_press(|p: &mut Pin, _: &mut Tx| zoom(p, 0.8)))
                    .child(text(format!("{}%", (p.zoom * 100.0).round())).font(ui::SMALL).color(hud.text).w(40.0).center())
                    .child(btn("zoom-in", &icons::PLUS, "Larger").on_press(|p: &mut Pin, _: &mut Tx| zoom(p, 1.25)))
                    .child(btn("fade", &icons::EYE_OFF, "Opacity").on_press(|p: &mut Pin, _: &mut Tx| {
                        p.opacity = if p.opacity > 0.9 { 0.6 } else if p.opacity > 0.5 { 0.35 } else { 1.0 };
                    }))
                    .child(btn("pin-copy", &icons::COPY, "Copy").on_press(|p: &mut Pin, _: &mut Tx| copy(p))),
            );
    }
    root
}
