//! Scrolling capture: the user scrolls the selected area and Snapr stitches the frames into one
//! tall image.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use rune::{
    Align, Color, Cx, DisplayTarget, El, OverlayHandle, OverlayInput, OverlayLevel, OverlayOptions, OverlayPlacement,
    OverlaySpec, ScreenEdge, Tx, row, text,
};
use snapr_core::Rect;
use snapr_history::Kind;
use snapr_scroll::{Push, Stitcher};

use crate::app::{self, Main, main_do};
use crate::ui;

const RUN: u8 = 0;
const DONE: u8 = 1;
const CANCEL: u8 = 2;

/// The tallest image a scrolling capture makes, in pixels.
const MAX_HEIGHT: u32 = 30_000;

pub struct Session {
    state: Arc<AtomicU8>,
    hud: OverlayHandle<ScrollHud>,
}

#[derive(Default)]
pub struct ScrollHud {
    pub height: u32,
    pub stuck: bool,
}

fn hud_spec() -> OverlaySpec<ScrollHud> {
    OverlaySpec::new("snapr-scroll-hud", (360.0, 52.0), hud_view).options(OverlayOptions {
        placement: Some(OverlayPlacement::Edge { edge: ScreenEdge::Top, margin: 12.0, align: Align::Center, inset: 0.0 }),
        display: DisplayTarget::UnderPointer,
        level: OverlayLevel::AboveStatus,
        exclude_from_capture: true,
        input: OverlayInput::All,
        ..Default::default()
    })
}

fn hud_view(h: &ScrollHud, _: &mut Cx<ScrollHud>) -> El {
    let p = ui::hud();
    let status = if h.stuck {
        "Scroll a little slower".to_owned()
    } else if h.height == 0 {
        "Scroll down slowly".to_owned()
    } else {
        format!("{} px captured", h.height)
    };
    row().key("scroll-wrap").w(360.0).h(52.0).center().child(
        row().key("scroll-hud")
            .h(42.0)
            .pl(16.0)
            .pr(5.0)
            .gap(8.0)
            .center()
            .radius(21.0)
            .fill(Color::srgba(0x1A_1B_20_F2))
            .border(1.0, p.border)
            .shadow(4.0, 16.0, p.shadow)
            .child(text(status).font(ui::LABEL).color(if h.stuck { Color::srgb(0xFF_C8_57) } else { p.text }).w(170.0))
            .child(ui::button(p, "scroll-cancel", "Cancel", false).on_press(|_: &mut ScrollHud, _: &mut Tx| main_do(|m, _| end(m, CANCEL))))
            .child(ui::button(p, "scroll-done", "Done", true).on_press(|_: &mut ScrollHud, _: &mut Tx| main_do(|m, _| end(m, DONE)))),
    )
}

pub fn start(m: &mut Main, rect: Rect) {
    app::restore_icons(m);
    let Some(app) = app::app() else { return };
    let state = Arc::new(AtomicU8::new(RUN));
    let hud = app.overlay(|| (hud_spec(), ScrollHud::default()));
    hud.show();
    m.scrolling = Some(Session { state: state.clone(), hud: hud.clone() });
    std::thread::spawn(move || {
        let first = match snapr_capture::capture_rect(rect) {
            Ok(img) => img,
            Err(e) => {
                main_do(move |m, _| {
                    end(m, CANCEL);
                    m.toast(format!("Capture failed: {e}"));
                });
                return;
            }
        };
        let scale = (first.width() as f64 / rect.w.max(1.0)) as f32;
        let mut stitcher = Stitcher::new(first, MAX_HEIGHT);
        while state.load(Ordering::SeqCst) == RUN {
            std::thread::sleep(Duration::from_millis(120));
            let Ok(frame) = snapr_capture::capture_rect(rect) else { continue };
            let pushed = stitcher.push(frame);
            let (height, stuck) = (stitcher.height(), pushed == Push::NoMatch);
            hud.update(move |h, _| {
                h.height = height;
                h.stuck = stuck;
            });
            if height >= MAX_HEIGHT {
                break;
            }
        }
        if state.load(Ordering::SeqCst) == CANCEL {
            return;
        }
        let img = stitcher.finish();
        main_do(|m, _| end(m, DONE));
        app::deliver(img, Kind::Scrolling, scale);
    });
}

fn end(m: &mut Main, how: u8) {
    if let Some(s) = m.scrolling.take() {
        s.state.store(how, Ordering::SeqCst);
        s.hud.close();
    }
}
