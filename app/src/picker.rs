//! The area picker: one full-screen overlay per display showing the frozen screen, dimmed
//! outside the selection, with a crosshair, a magnifier and window highlighting.

use std::sync::Arc;

use rune::tok::radius;
use rune::{
    Color, Cursor, Cx, DisplayTarget, El, Key, KeyEvent, KeyPolicy, OverlayInput, OverlayLevel, OverlayOptions,
    OverlayPlacement, OverlaySpec, Phase, Pixels, SurfaceFit, Tx, el, icon, row, text,
};
use snapr_capture::{DisplayInfo, DisplayShot, WindowInfo};
use snapr_core::geom::Mapping;
use snapr_core::{Point, Rect};
use snapr_history::Kind;
use snapr_record::Format;

use crate::app::{self, Main, main_do};
use crate::{icons, pin, record, scroll, ui};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Select, then pick what to do from a toolbar.
    AllInOne,
    Area,
    Window,
    Fullscreen,
    Text,
    Scroll,
    Timer,
    Record(Format),
}

impl Mode {
    fn hint(self) -> &'static str {
        match self {
            Mode::AllInOne => "Drag to select, then choose an action",
            Mode::Area => "Drag to capture an area · Space for windows",
            Mode::Window => "Click a window to capture it",
            Mode::Fullscreen => "Click a display to capture it",
            Mode::Text => "Select the text to copy",
            Mode::Scroll => "Select the area that scrolls",
            Mode::Timer => "Select an area for the self-timer",
            Mode::Record(Format::Mp4) => "Select an area to record",
            Mode::Record(Format::Gif) => "Select an area to record as GIF",
        }
    }
    /// Whether dragging draws a selection (otherwise only clicks count).
    fn drags(self) -> bool { !matches!(self, Mode::Window | Mode::Fullscreen) }
}

#[derive(Clone, Copy, Debug)]
enum Grab {
    Move(Rect),
    /// Which edges follow the pointer: left, top, right, bottom.
    Edges(Rect, [bool; 4]),
}

/// What the user chose to do with the selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Finish {
    Screenshot,
    Text,
    Pin,
    Scroll,
    Timer,
    Record(Format),
}

pub struct Picker {
    pub mode: Mode,
    pub shot: Arc<DisplayShot>,
    pub px: Pixels,
    pub windows: Arc<Vec<WindowInfo>>,
    /// The overlay's size in points, measured from pointer events.
    pub size: (f32, f32),
    pub pointer: Option<(f32, f32)>,
    pub sel: Option<Rect>,
    anchor: Option<(f32, f32)>,
    grab: Option<Grab>,
    /// A selection is up and the toolbar shows (all-in-one mode).
    pub adjusting: bool,
    /// Space toggles between drawing an area and picking windows.
    pub window_mode: bool,
    pub magnifier: bool,
    pub crosshair: bool,
    done: bool,
}

impl Picker {
    pub fn new(mode: Mode, shot: Arc<DisplayShot>, windows: Arc<Vec<WindowInfo>>) -> Self {
        let s = app::settings();
        let px = ui::pixels(&shot.image);
        let scale = shot.pixel_scale() as f32;
        let size = (shot.image.width() as f32 / scale.max(0.5), shot.image.height() as f32 / scale.max(0.5));
        Picker {
            mode,
            shot,
            px,
            windows,
            size,
            pointer: None,
            sel: None,
            anchor: None,
            grab: None,
            adjusting: false,
            window_mode: mode == Mode::Window,
            magnifier: s.show_magnifier,
            crosshair: s.show_crosshair,
            done: false,
        }
    }

    fn mapping(&self) -> Mapping {
        Mapping {
            native: self.shot.display.bounds,
            logical: (self.size.0 as f64, self.size.1 as f64),
            pixels: (self.shot.image.width(), self.shot.image.height()),
        }
    }

    fn bounds(&self) -> Rect { Rect::new(0.0, 0.0, self.size.0 as f64, self.size.1 as f64) }

    /// The front-most window under the pointer, in local points, clipped to this display.
    pub fn hovered_window(&self) -> Option<(usize, Rect)> {
        if self.anchor.is_some() || self.adjusting || self.mode == Mode::Fullscreen {
            return None;
        }
        if self.mode.drags() && !self.window_mode && self.mode != Mode::AllInOne && self.mode != Mode::Area {
            return None;
        }
        let (x, y) = self.pointer?;
        let map = self.mapping();
        let p = Point::new(x as f64, y as f64);
        self.windows.iter().enumerate().find_map(|(i, w)| {
            let clipped = w.bounds.intersect(&self.shot.display.bounds)?;
            let local = map.native_to_local(&clipped);
            local.contains(p).then_some((i, local))
        })
    }

    fn pixel_at(&self, x: f32, y: f32) -> Option<[u8; 4]> {
        let k = self.shot.image.width() as f32 / self.size.0.max(1.0);
        let (px, py) = ((x * k) as u32, (y * k) as u32);
        (px < self.shot.image.width() && py < self.shot.image.height()).then(|| self.shot.image.get_pixel(px, py).0)
    }
}

const NAMES: [&str; 8] = ["snapr-picker-0", "snapr-picker-1", "snapr-picker-2", "snapr-picker-3", "snapr-picker-4", "snapr-picker-5", "snapr-picker-6", "snapr-picker-7"];

fn target(d: &DisplayInfo) -> Option<DisplayTarget> {
    #[cfg(target_os = "macos")]
    return Some(DisplayTarget::Native(rune::NativeDisplayId::MacOS(d.id)));
    #[cfg(target_os = "windows")]
    return Some(DisplayTarget::Native(rune::NativeDisplayId::Windows(d.id as isize)));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return d.primary.then_some(DisplayTarget::Primary);
}

pub fn spec(index: usize, d: &DisplayInfo, display: DisplayTarget) -> OverlaySpec<Picker> {
    OverlaySpec::new(NAMES[index.min(NAMES.len() - 1)], (d.bounds.w as f32, d.bounds.h as f32), view)
        .options(OverlayOptions {
            placement: Some(OverlayPlacement::FullScreen),
            display,
            level: OverlayLevel::AboveStatus,
            exclude_from_capture: true,
            keys: KeyPolicy::OnDemand,
            input: OverlayInput::All,
            ..Default::default()
        })
        .on_key(on_key)
}

/// Freezes every display and shows the picker on each.
pub fn open(m: &mut Main, mode: Mode) {
    if !m.pickers.is_empty() {
        return;
    }
    app::hide_icons_for_capture(m);
    let wait = m.icons_hidden_for_capture;
    std::thread::spawn(move || {
        if wait {
            // Finder or Explorer needs a moment to redraw the desktop without icons.
            std::thread::sleep(std::time::Duration::from_millis(900));
        }
        let shots = match snapr_capture::capture_all() {
            Ok(s) => s,
            Err(e) => {
                main_do(move |m, _| {
                    app::restore_icons(m);
                    m.toast(match e {
                        snapr_capture::CaptureError::PermissionDenied => "Snapr needs screen recording permission".to_owned(),
                        e => format!("Capture failed: {e}"),
                    });
                });
                return;
            }
        };
        let windows = Arc::new(snapr_capture::windows().unwrap_or_default());
        main_do(move |m, _| {
            let Some(app) = app::app() else { return };
            for (i, shot) in shots.into_iter().enumerate() {
                let Some(display) = target(&shot.display) else { continue };
                let shot = Arc::new(shot);
                let windows = windows.clone();
                let handle = app.overlay(move || (spec(i, &shot.display, display), Picker::new(mode, shot, windows)));
                handle.show();
                if m.pickers.is_empty() {
                    handle.request_keys();
                }
                m.pickers.push(handle);
            }
        });
    });
}

pub fn close_all(m: &mut Main) {
    for h in m.pickers.drain(..) {
        h.close();
    }
}

fn cancel(s: &mut Picker) {
    s.done = true;
    main_do(|m, _| {
        close_all(m);
        app::restore_icons(m);
    });
}

fn on_key(s: &mut Picker, ev: &KeyEvent, _: &mut Tx) -> bool {
    match &ev.key {
        Key::Escape => {
            if s.adjusting {
                s.adjusting = false;
                s.sel = None;
            } else {
                cancel(s);
            }
        }
        Key::Enter => {
            if s.sel.is_some() {
                let what = default_finish(s.mode);
                finish_rect(s, what);
            } else if s.mode == Mode::Fullscreen {
                finish_display(s);
            }
        }
        Key::Text(t) if t == " " => {
            if matches!(s.mode, Mode::Area | Mode::AllInOne | Mode::Window) {
                s.window_mode = !s.window_mode;
            }
        }
        Key::Left | Key::Right | Key::Up | Key::Down if s.adjusting => {
            let step = if ev.mods.shift { 10.0 } else { 1.0 };
            let (dx, dy) = match ev.key {
                Key::Left => (-step, 0.0),
                Key::Right => (step, 0.0),
                Key::Up => (0.0, -step),
                _ => (0.0, step),
            };
            let b = s.bounds();
            if let Some(r) = &mut s.sel {
                *r = r.translate(dx, dy).clamp_within(&b);
            }
        }
        _ => return false,
    }
    true
}

fn default_finish(mode: Mode) -> Finish {
    match mode {
        Mode::Text => Finish::Text,
        Mode::Scroll => Finish::Scroll,
        Mode::Timer => Finish::Timer,
        Mode::Record(f) => Finish::Record(f),
        _ => Finish::Screenshot,
    }
}

const HANDLE: f32 = 8.0;

fn grab_at(sel: Rect, x: f32, y: f32) -> Option<Grab> {
    let (x, y) = (x as f64, y as f64);
    let t = HANDLE as f64;
    let near = |a: f64, b: f64| (a - b).abs() <= t;
    let inside_y = y >= sel.y - t && y <= sel.bottom() + t;
    let inside_x = x >= sel.x - t && x <= sel.right() + t;
    let edges = [
        near(x, sel.x) && inside_y,
        near(y, sel.y) && inside_x,
        near(x, sel.right()) && inside_y,
        near(y, sel.bottom()) && inside_x,
    ];
    if edges.iter().any(|e| *e) {
        return Some(Grab::Edges(sel, edges));
    }
    sel.contains(Point::new(x, y)).then_some(Grab::Move(sel))
}

fn on_drag(s: &mut Picker, d: &mut rune::Drag, _: &mut Tx) {
    s.size = (d.w, d.h);
    let clamp = |v: f32, max: f32| v.clamp(0.0, max);
    let (x, y) = (clamp(d.x, d.w), clamp(d.y, d.h));
    s.pointer = Some((x, y));
    match d.phase {
        Phase::Down => {
            if !s.mode.drags() || s.window_mode {
                return;
            }
            if s.adjusting && let Some(sel) = s.sel && let Some(g) = grab_at(sel, d.start_x, d.start_y) {
                s.grab = Some(g);
                return;
            }
            s.adjusting = false;
            s.grab = None;
            s.anchor = Some((d.start_x, d.start_y));
            s.sel = None;
        }
        Phase::Move => {
            if let Some((ax, ay)) = s.anchor {
                s.sel = Some(Rect::from_corners(Point::new(ax as f64, ay as f64), Point::new(x as f64, y as f64)));
            } else if let Some(g) = s.grab {
                let b = s.bounds();
                let (dx, dy) = (d.dx as f64, d.dy as f64);
                s.sel = Some(match g {
                    Grab::Move(r) => r.translate(dx, dy).clamp_within(&b),
                    Grab::Edges(r, [l, t, rt, bm]) => {
                        let (mut x0, mut y0, mut x1, mut y1) = (r.x, r.y, r.right(), r.bottom());
                        if l { x0 += dx; }
                        if t { y0 += dy; }
                        if rt { x1 += dx; }
                        if bm { y1 += dy; }
                        Rect::from_corners(Point::new(x0, y0), Point::new(x1, y1)).intersect(&b).unwrap_or(r)
                    }
                });
            }
        }
        Phase::Up => {
            s.grab = None;
            if s.anchor.take().is_some() {
                match s.sel {
                    Some(r) if r.w >= 3.0 && r.h >= 3.0 => {
                        if s.mode == Mode::AllInOne {
                            s.adjusting = true;
                        } else {
                            finish_rect(s, default_finish(s.mode));
                        }
                    }
                    _ => s.sel = None,
                }
            }
        }
    }
}

fn on_click(s: &mut Picker, _: &mut Tx) {
    s.anchor = None;
    if s.done || s.adjusting {
        return;
    }
    if s.mode == Mode::Fullscreen {
        finish_display(s);
        return;
    }
    let Some((i, local)) = s.hovered_window() else { return };
    match s.mode {
        Mode::AllInOne | Mode::Area | Mode::Window => {
            let info = s.windows[i].clone();
            finish_window(s, info);
        }
        other => {
            s.sel = Some(local);
            finish_rect(s, default_finish(other));
        }
    }
}

/// Closes every picker and hands the selection to the chosen action.
fn finish_rect(s: &mut Picker, what: Finish) {
    let Some(sel) = s.sel else { return };
    if s.done {
        return;
    }
    s.done = true;
    let map = s.mapping();
    let native = map.local_to_native(&sel);
    let shot = s.shot.clone();
    app::update_settings(|st| st.previous_area = Some(native));
    main_do(move |m, _| {
        close_all(m);
        run_finish(m, what, native, &shot);
    });
}

fn finish_display(s: &mut Picker) {
    s.sel = Some(s.bounds());
    s.done = true;
    let shot = s.shot.clone();
    main_do(move |m, _| {
        close_all(m);
        let scale = shot.pixel_scale() as f32;
        let img = shot.image.clone();
        std::thread::spawn(move || app::deliver(img, Kind::Screenshot, scale));
        let _ = m;
    });
}

fn finish_window(s: &mut Picker, info: WindowInfo) {
    s.done = true;
    let shot = s.shot.clone();
    main_do(move |m, _| {
        close_all(m);
        let _ = m;
        std::thread::spawn(move || {
            let scale = shot.pixel_scale() as f32;
            let img = match snapr_capture::capture_window(info.id) {
                Ok(img) => img,
                Err(e) => {
                    log::warn!("window capture failed ({e}), cropping the frozen screen instead");
                    match shot.crop_native(info.bounds) {
                        Some(img) => img,
                        None => return main_do(|m, _| m.toast("That window couldn't be captured")),
                    }
                }
            };
            let img = if app::settings().window_shadow { snapr_annotate::window_shadow(&img, scale) } else { img };
            app::deliver(img, Kind::Window, scale);
        });
    });
}

pub fn run_finish(m: &mut Main, what: Finish, native: Rect, shot: &DisplayShot) {
    let scale = shot.pixel_scale() as f32;
    match what {
        Finish::Screenshot => {
            let Some(img) = shot.crop_native(native) else { return m.toast("Nothing selected") };
            std::thread::spawn(move || app::deliver(img, Kind::Screenshot, scale));
        }
        Finish::Text => {
            let Some(img) = shot.crop_native(native) else { return };
            app::restore_icons(m);
            std::thread::spawn(move || {
                let result = snapr_ocr::recognize(&img);
                main_do(move |m, _| match result {
                    Ok(t) if t.trim().is_empty() => m.toast("No text found"),
                    Ok(t) => match app::copy_text(&t) {
                        Ok(()) => {
                            let lines = t.lines().count();
                            m.toast(if lines == 1 { "Copied 1 line of text".to_owned() } else { format!("Copied {lines} lines of text") });
                        }
                        Err(e) => m.toast(format!("Couldn't copy: {e}")),
                    },
                    Err(e) => m.toast(e.to_string()),
                });
            });
        }
        Finish::Pin => {
            app::restore_icons(m);
            if let Some(img) = shot.crop_native(native) {
                pin::open(Arc::new(img), scale, Some(native));
            }
        }
        Finish::Timer => record::self_timer(m, native),
        Finish::Record(format) => record::start(m, native, format),
        Finish::Scroll => scroll::start(m, native),
    }
}

// ---------------------------------------------------------------------------------------------
// View

pub(crate) fn view(s: &Picker, cx: &mut Cx<Picker>) -> El {
    let (w, h) = cx.window_size();
    let p = ui::hud();
    let shade = Color::srgba(0x00_00_00_73);
    let hovered = s.hovered_window();
    let hole = s.sel.or(hovered.map(|(_, r)| r));

    let mut root = el()
        .key("picker")
        .w(w)
        .h(h)
        .pixels_fit(&s.px, SurfaceFit::Stretch)
        .cursor(if s.window_mode || !s.mode.drags() { Cursor::Pointer } else { Cursor::Crosshair })
        .drag_threshold(2.0)
        .on_pointer_move_local(|s: &mut Picker, e, _| {
            s.size = (e.w, e.h);
            s.pointer = Some((e.x, e.y));
        })
        .on_drag(on_drag)
        .on_press(on_click);

    // Dim everything but the hole.
    root = match hole {
        Some(r) => {
            let (x, y, rw, rh) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
            root.child(el().key("dim-t").absolute(0.0, 0.0).size(w, y.max(0.0)).fill(shade))
                .child(el().key("dim-b").absolute(0.0, y + rh).size(w, (h - y - rh).max(0.0)).fill(shade))
                .child(el().key("dim-l").absolute(0.0, y).size(x.max(0.0), rh).fill(shade))
                .child(el().key("dim-r").absolute(x + rw, y).size((w - x - rw).max(0.0), rh).fill(shade))
        }
        None => root.child(el().key("dim").absolute(0.0, 0.0).size(w, h).fill(shade)),
    };

    if let Some((i, r)) = hovered.filter(|_| s.sel.is_none()) {
        let info = &s.windows[i];
        root = root
            .child(
                el().key("win-hl")
                    .absolute(r.x as f32, r.y as f32)
                    .size(r.w as f32, r.h as f32)
                    .fill(p.accent.alpha(0.18))
                    .border(2.0, p.accent),
            )
            .child(badge(&info.label(), (r.x as f32 + 8.0).min(w - 220.0), (r.y as f32 + 8.0).max(8.0)));
    }

    if let Some(r) = s.sel {
        let (x, y, rw, rh) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        root = root.child(el().key("sel").absolute(x, y).size(rw, rh).border(1.0, Color::WHITE));
        if s.adjusting {
            for (k, hx, hy) in [
                ("h-nw", x, y), ("h-n", x + rw / 2.0, y), ("h-ne", x + rw, y),
                ("h-w", x, y + rh / 2.0), ("h-e", x + rw, y + rh / 2.0),
                ("h-sw", x, y + rh), ("h-s", x + rw / 2.0, y + rh), ("h-se", x + rw, y + rh),
            ] {
                root = root.child(
                    el().key(k)
                        .absolute(hx - 4.5, hy - 4.5)
                        .size(9.0, 9.0)
                        .radius(4.5)
                        .fill(Color::WHITE)
                        .border(1.0, p.accent)
                        .shadow(1.0, 3.0, p.shadow),
                );
            }
        }
        let k = s.shot.image.width() as f32 / w.max(1.0);
        let label = format!("{} × {}", (rw * k).round() as u32, (rh * k).round() as u32);
        let by = if y > 30.0 { y - 28.0 } else { y + 6.0 };
        root = root.child(badge(&label, x, by));
        if s.adjusting {
            root = root.child(toolbar(s, x, y, rw, rh, w, h));
        }
    }

    if let Some((px, py)) = s.pointer
        && !s.adjusting
    {
        if s.crosshair && s.mode.drags() && !s.window_mode {
            let line = Color::WHITE.alpha(0.55);
            root = root
                .child(el().key("cross-v").absolute(px, 0.0).size(1.0, h).fill(line))
                .child(el().key("cross-h").absolute(0.0, py).size(w, 1.0).fill(line));
        }
        if s.magnifier && s.mode.drags() && !s.window_mode {
            root = root.child(magnifier(s, px, py, w, h));
        }
    }

    root.child(hint(s, w))
}

fn badge(label: &str, x: f32, y: f32) -> El {
    let p = ui::hud();
    row().key("badge")
        .absolute(x, y)
        .h(22.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(Color::srgba(0x10_11_14_E6))
        .child(text(label).font(ui::SMALL).color(p.text))
}

fn hint(s: &Picker, w: f32) -> El {
    let p = ui::hud();
    let label = if s.window_mode && s.mode != Mode::Window { "Click a window · Space to draw an area" } else { s.mode.hint() };
    row().key("hint")
        .absolute((w / 2.0 - 190.0).max(8.0), 18.0)
        .w(380.0)
        .h(34.0)
        .center()
        .gap(8.0)
        .radius(17.0)
        .fill(Color::srgba(0x14_15_19_E0))
        .border(1.0, p.border)
        .shadow(4.0, 16.0, p.shadow)
        .child(text(label).font(ui::LABEL).color(p.text))
        .child(text("Esc").font(ui::SMALL).color(p.faint))
}

const MAG: f32 = 132.0;
const ZOOM: f32 = 8.0;

fn magnifier(s: &Picker, px: f32, py: f32, w: f32, h: f32) -> El {
    let p = ui::hud();
    let mut mx = px + 24.0;
    let mut my = py + 24.0;
    if mx + MAG > w { mx = px - 24.0 - MAG; }
    if my + MAG + 24.0 > h { my = py - 24.0 - MAG - 24.0; }
    let color = s.pixel_at(px, py).map(|[r, g, b, _]| format!("#{r:02X}{g:02X}{b:02X}")).unwrap_or_default();
    let k = s.shot.image.width() as f32 / w.max(1.0);
    rune::col()
        .key("magnifier")
        .absolute(mx, my)
        .gap(4.0)
        .child(
            el().key("lens")
                .size(MAG, MAG)
                .radius(radius::LG)
                .clip_rounded(radius::LG)
                .border(2.0, Color::WHITE)
                .shadow(6.0, 18.0, p.shadow)
                .fill(Color::BLACK)
                .child(
                    el().key("zoomed")
                        .absolute(MAG / 2.0 - px * ZOOM, MAG / 2.0 - py * ZOOM)
                        .size(w * ZOOM, h * ZOOM)
                        .pixels_fit(&s.px, SurfaceFit::Stretch)
                        .image_filter(rune::ImageFilter::Nearest),
                )
                .child(el().key("pixel").absolute(MAG / 2.0 - ZOOM / 2.0, MAG / 2.0 - ZOOM / 2.0).size(ZOOM, ZOOM).border(1.0, p.accent)),
        )
        .child(
            row().key("mag-info")
                .w(MAG)
                .h(22.0)
                .center()
                .gap(6.0)
                .radius(radius::SM)
                .fill(Color::srgba(0x10_11_14_E6))
                .child(text(format!("{}, {}", (px * k) as u32, (py * k) as u32)).font(ui::SMALL).color(p.muted))
                .child(text(color).font(ui::SMALL).color(p.text)),
        )
}

fn toolbar(s: &Picker, x: f32, y: f32, rw: f32, rh: f32, w: f32, h: f32) -> El {
    let p = ui::hud();
    let tw = 10.0 * 36.0 + 24.0;
    let tx = (x + rw / 2.0 - tw / 2.0).clamp(8.0, (w - tw - 8.0).max(8.0));
    let ty = if y + rh + 56.0 < h { y + rh + 10.0 } else if y > 56.0 { y - 50.0 } else { y + rh - 54.0 };
    let _ = s;
    let action = |key: &'static str, glyph: &'static rune::Icon, tip: &'static str, what: Finish| {
        ui::icon_button(p, key, glyph, tip, false).on_press(move |s: &mut Picker, _: &mut Tx| finish_rect(s, what))
    };
    row().key("toolbar")
        .absolute(tx, ty)
        .h(44.0)
        .px(6.0)
        .gap(4.0)
        .center()
        .radius(radius::LG)
        .fill(Color::srgba(0x1A_1B_20_F2))
        .border(1.0, p.border)
        .shadow(6.0, 20.0, p.shadow)
        .child(action("t-shot", &icons::CAMERA, "Screenshot", Finish::Screenshot))
        .child(action("t-mp4", &icons::RECORD, "Record video", Finish::Record(Format::Mp4)))
        .child(action("t-gif", &icons::GIF, "Record GIF", Finish::Record(Format::Gif)))
        .child(action("t-ocr", &icons::TEXT_SCAN, "Copy text", Finish::Text))
        .child(action("t-pin", &icons::PIN, "Pin to screen", Finish::Pin))
        .child(action("t-scroll", &icons::SCROLL, "Scrolling capture", Finish::Scroll))
        .child(action("t-timer", &icons::TIMER, "Self-timer", Finish::Timer))
        .child(ui::vsep(p))
        .child(ui::icon_button(p, "t-cancel", &icons::CLOSE, "Cancel", false).on_press(|s: &mut Picker, _: &mut Tx| cancel(s)))
        .child(
            el().key("t-ok")
                .role("button")
                .label("Capture")
                .size(32.0, 32.0)
                .center()
                .radius(radius::MD)
                .fill(p.accent)
                .on_press(|s: &mut Picker, _: &mut Tx| finish_rect(s, Finish::Screenshot))
                .child(icon(&icons::CHECK, 18.0).color(Color::WHITE)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grabs_edges_corners_and_body() {
        let r = Rect::new(100.0, 100.0, 200.0, 100.0);
        assert!(matches!(grab_at(r, 100.0, 100.0), Some(Grab::Edges(_, [true, true, false, false]))));
        assert!(matches!(grab_at(r, 300.0, 150.0), Some(Grab::Edges(_, [false, false, true, false]))));
        assert!(matches!(grab_at(r, 200.0, 150.0), Some(Grab::Move(_))));
        assert!(grab_at(r, 10.0, 10.0).is_none());
    }
}
