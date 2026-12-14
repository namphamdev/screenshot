//! Screen recording (MP4 and GIF) with its floating control bar, the countdown, and the
//! self-timer.

use std::time::Duration;

use rune::{
    Align, Color, Cx, DisplayTarget, El, OverlayHandle, OverlayInput, OverlayLevel, OverlayOptions, OverlayPlacement,
    OverlaySpec, ScreenEdge, Tx, el, icon, row, text,
};
use snapr_core::Rect;
use snapr_history::Kind;
use snapr_record::{Format, Options, Recorder};

use crate::app::{self, Main, main_do};
use crate::{icons, quick, ui};

pub struct Session {
    recorder: Recorder,
    hud: OverlayHandle<Hud>,
    frame: Option<OverlayHandle<()>>,
}

#[derive(Default)]
pub struct Hud {
    pub format: Option<Format>,
    pub elapsed: u64,
    pub paused: bool,
}

fn hud_spec() -> OverlaySpec<Hud> {
    OverlaySpec::new("snapr-record-hud", (260.0, 48.0), hud_view).options(OverlayOptions {
        placement: Some(OverlayPlacement::Edge { edge: ScreenEdge::Top, margin: 12.0, align: Align::Center, inset: 0.0 }),
        display: DisplayTarget::UnderPointer,
        level: OverlayLevel::AboveStatus,
        exclude_from_capture: true,
        input: OverlayInput::All,
        ..Default::default()
    })
}

fn hud_view(h: &Hud, _: &mut Cx<Hud>) -> El {
    let p = ui::hud();
    let btn = |key: &'static str, glyph: &'static rune::Icon, tip: &str, color: Color| {
        el().key(key).role("button").label(tip).size(30.0, 30.0).center().radius(15.0)
            .hover(p.hover).press(p.press)
            .child(icon(glyph, 15.0).color(color))
    };
    let dot = if h.paused { p.muted } else { p.danger };
    row().key("hud-wrap").w(260.0).h(48.0).center().child(
        row().key("hud")
            .h(40.0)
            .px(10.0)
            .gap(6.0)
            .center()
            .radius(20.0)
            .fill(Color::srgba(0x1A_1B_20_F2))
            .border(1.0, p.border)
            .shadow(4.0, 16.0, p.shadow)
            .child(el().key("dot").size(10.0, 10.0).radius(5.0).fill(dot))
            .child(text(match h.format { Some(Format::Gif) => "GIF", _ => "REC" }).font(ui::SMALL).color(p.muted))
            .child(text(ui::clock(h.elapsed)).font(ui::MONO).color(p.text).w(44.0))
            .child(
                btn("pause", if h.paused { &icons::PLAY } else { &icons::PAUSE }, if h.paused { "Resume" } else { "Pause" }, p.text)
                    .on_press(|_: &mut Hud, _: &mut Tx| main_do(|m, _| toggle_pause(m))),
            )
            .child(btn("stop", &icons::STOP, "Stop and save", p.danger).on_press(|_: &mut Hud, _: &mut Tx| main_do(|m, _| stop(m))))
            .child(btn("discard", &icons::TRASH, "Discard", p.muted).on_press(|_: &mut Hud, _: &mut Tx| main_do(|m, _| cancel(m)))),
    )
}

/// The red outline around the recorded area. macOS only: there the overlay can be placed in
/// the same global points the area is measured in.
fn frame_overlay(rect: Rect) -> Option<OverlayHandle<()>> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let app = app::app()?;
    let pad = 3.0;
    let (w, h) = (rect.w as f32 + 2.0 * pad, rect.h as f32 + 2.0 * pad);
    let handle = app.overlay(move || {
        let spec = OverlaySpec::new("snapr-record-frame", (w, h), |_: &(), cx: &mut Cx<()>| {
            let (w, h) = cx.window_size();
            el().key("frame").w(w).h(h).border(2.0, Color::srgb(0xFF_45_3A)).radius(4.0)
        })
        .options(OverlayOptions {
            placement: Some(OverlayPlacement::Rect { x: rect.x as f32 - pad, y: rect.y as f32 - pad, width: w, height: h }),
            display: DisplayTarget::Primary,
            level: OverlayLevel::Status,
            exclude_from_capture: true,
            input: OverlayInput::None,
            ..Default::default()
        });
        (spec, ())
    });
    handle.show();
    Some(handle)
}

#[derive(Default)]
pub struct Countdown {
    pub n: u32,
}

fn countdown_spec() -> OverlaySpec<Countdown> {
    OverlaySpec::new("snapr-countdown", (180.0, 180.0), |c: &Countdown, _: &mut Cx<Countdown>| {
        let p = ui::hud();
        el().key("cd-wrap").w(180.0).h(180.0).center().child(
            el().key("cd").size(150.0, 150.0).radius(75.0).center()
                .fill(Color::srgba(0x14_15_19_D9))
                .border(1.0, p.border)
                .child(text(c.n.to_string()).font(ui::HUGE).color(Color::WHITE)),
        )
    })
    .options(OverlayOptions {
        placement: Some(OverlayPlacement::Edge { edge: ScreenEdge::Top, margin: 240.0, align: Align::Center, inset: 0.0 }),
        display: DisplayTarget::UnderPointer,
        level: OverlayLevel::AboveOverlays,
        exclude_from_capture: true,
        input: OverlayInput::None,
        ..Default::default()
    })
}

/// Counts down `secs` seconds on screen, then runs `then` on the UI thread.
pub fn countdown(secs: u32, then: impl FnOnce(&mut Main, &mut Tx) + Send + 'static) {
    let Some(app) = app::app() else { return };
    if secs == 0 {
        main_do(then);
        return;
    }
    let overlay = app.overlay(|| (countdown_spec(), Countdown::default()));
    overlay.update(move |c, _| c.n = secs);
    overlay.show();
    std::thread::spawn(move || {
        for n in (1..=secs).rev() {
            overlay.update(move |c, _| c.n = n);
            std::thread::sleep(Duration::from_secs(1));
        }
        overlay.close();
        // Give the countdown a frame to leave the screen before anything is captured.
        std::thread::sleep(Duration::from_millis(120));
        main_do(then);
    });
}

/// Captures `rect` live after the self-timer delay.
pub fn self_timer(m: &mut Main, rect: Rect) {
    let secs = app::settings().self_timer_seconds.clamp(1, 60);
    let _ = m;
    countdown(secs, move |_, _| {
        std::thread::spawn(move || match snapr_capture::capture_rect(rect) {
            Ok(img) => {
                let scale = (img.width() as f64 / rect.w.max(1.0)) as f32;
                app::deliver(img, Kind::Screenshot, scale);
            }
            Err(e) => main_do(move |m, _| m.toast(format!("Capture failed: {e}"))),
        });
    });
}

/// Starts recording `rect` (native coordinates), after the countdown when it's on.
pub fn start(m: &mut Main, rect: Rect, format: Format) {
    app::restore_icons(m);
    let s = app::settings();
    let secs = if s.record_countdown { 3 } else { 0 };
    countdown(secs, move |m, _| begin(m, rect, format));
}

fn begin(m: &mut Main, rect: Rect, format: Format) {
    if m.recording.is_some() {
        return;
    }
    let s = app::settings();
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let out = std::env::temp_dir().join(format!("snapr-recording-{stamp}.{}", format.extension()));
    let options = Options {
        rect,
        format,
        fps: if format == Format::Gif { s.gif_fps } else { s.record_fps },
        show_cursor: s.record_show_cursor,
        gif_max_width: s.gif_max_width,
        out,
    };
    let recorder = match Recorder::start(options) {
        Ok(r) => r,
        Err(e) => return m.toast(format!("Couldn't start recording: {e}")),
    };
    let Some(app) = app::app() else { return };
    let hud = {
        let h = app.overlay(move || (hud_spec(), Hud { format: Some(format), ..Hud::default() }));
        h.show();
        h
    };
    let frame = frame_overlay(rect);
    m.recording = Some(Session { recorder, hud, frame });
    tray_recording(m, true);
    // Tick the timer.
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(500));
        let (tx, rx) = std::sync::mpsc::channel();
        main_do(move |m, _| {
            let alive = match &m.recording {
                Some(s) => {
                    let secs = s.recorder.elapsed().as_secs();
                    let paused = s.recorder.is_paused();
                    s.hud.update(move |h, _| {
                        h.elapsed = secs;
                        h.paused = paused;
                    });
                    if let Some(err) = s.recorder.error() {
                        log::error!("recording error: {err}");
                    }
                    true
                }
                None => false,
            };
            let _ = tx.send(alive);
        });
        if !rx.recv_timeout(Duration::from_secs(5)).unwrap_or(false) {
            break;
        }
    });
}

fn tray_recording(m: &mut Main, on: bool) {
    if let Ok(guard) = m.tray.lock() && let Some(tray) = guard.as_ref() {
        tray.set_menu(crate::tray::menu(on));
        tray.set_title(if on { "REC" } else { "" });
    }
}

pub fn toggle_pause(m: &mut Main) {
    if let Some(s) = &m.recording {
        let paused = !s.recorder.is_paused();
        s.recorder.set_paused(paused);
        s.hud.update(move |h, _| h.paused = paused);
    }
}

pub fn cancel(m: &mut Main) {
    if let Some(s) = m.recording.take() {
        s.hud.close();
        if let Some(f) = s.frame {
            f.close();
        }
        tray_recording(m, false);
        let finishing = s.recorder.end_capture();
        std::thread::spawn(move || finishing.discard());
        m.toast("Recording discarded");
    }
}

/// Stops the recording, files it in history and shows it in Quick Access.
pub fn stop(m: &mut Main) {
    let Some(s) = m.recording.take() else { return };
    s.hud.close();
    if let Some(f) = s.frame {
        f.close();
    }
    tray_recording(m, false);
    m.toast("Finishing the recording…");
    let finishing = s.recorder.end_capture();
    std::thread::spawn(move || {
        let out = match finishing.finish() {
            Ok(o) => o,
            Err(e) => return main_do(move |m, _| m.toast(format!("Recording failed: {e}"))),
        };
        let kind = if out.format == Format::Gif { Kind::Gif } else { Kind::Video };
        let st = app::settings();
        let entry = app::with_history(|h| h.add_file(&out.path, kind, &out.poster)).and_then(|r| r.ok());
        let _ = std::fs::remove_file(&out.path);
        let Some(entry) = entry else {
            return main_do(|m, _| m.toast("Couldn't keep the recording"));
        };
        let file = app::with_history(|h| h.item_path(&entry)).unwrap_or_default();
        if st.copy_after_capture {
            let _ = app::copy_file(&file);
        }
        if st.save_after_capture && let Ok(path) = quick::save_recording(&file, &st, kind) {
            app::with_history(|h| h.mark_saved(&entry.id, &path));
        }
        let card = quick::Card::recording(&out.poster, entry.id.clone(), kind, file, out.duration);
        main_do(move |m, _| {
            if st.show_quick_access && let Some(q) = &m.quick {
                quick::push(q, card, &st);
            } else {
                m.toast("Recording saved to history");
            }
        });
    });
}
