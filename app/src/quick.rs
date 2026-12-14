//! Quick Access: the stack of fresh captures in a screen corner, with Copy, Save, Annotate, Pin
//! and drag and drop. Also the small toast that confirms things like "Copied 3 lines".

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use image::RgbaImage;
use rune::tok::radius;
use rune::{
    Align, Color, ContentSizing, Cx, DisplayTarget, DragItem, El, OverlayHandle, OverlayInput, OverlayLevel,
    OverlayOptions, OverlayPlacement, OverlaySpec, Pixels, ScreenEdge, SurfaceFit, Tx, col, el, icon, row, text,
};
use snapr_core::{Settings, VideoQuality};
use snapr_core::settings::Corner;
use snapr_history::Kind;

use crate::app::{self, main_do};
use crate::{icons, pin, ui};

pub const WIDTH: f32 = 248.0;

pub struct Card {
    pub id: u64,
    pub entry: String,
    pub kind: Kind,
    /// The history copy of the capture.
    pub file: PathBuf,
    pub thumb: Pixels,
    pub size: (u32, u32),
    pub image: Option<Arc<RgbaImage>>,
    pub scale: f32,
    pub saved: Option<PathBuf>,
    pub hovered: bool,
    pub duration: Option<Duration>,
}

impl Card {
    /// Builds a card off the UI thread (making the thumbnail takes a moment on big captures).
    pub fn image(image: Arc<RgbaImage>, scale: f32, entry: String, kind: Kind, file: PathBuf, saved: Option<PathBuf>) -> Card {
        let thumb = ui::pixels(&snapr_history::thumbnail(&image, (WIDTH * 2.0) as u32));
        Card { id: 0, entry, kind, file, thumb, size: image.dimensions(), image: Some(image), scale, saved, hovered: false, duration: None }
    }

    pub fn recording(poster: &RgbaImage, entry: String, kind: Kind, file: PathBuf, duration: Duration) -> Card {
        let thumb = ui::pixels(&snapr_history::thumbnail(poster, (WIDTH * 2.0) as u32));
        Card { id: 0, entry, kind, file, thumb, size: poster.dimensions(), image: None, scale: 1.0, saved: None, hovered: false, duration: Some(duration) }
    }
}

#[derive(Default)]
pub struct Quick {
    pub cards: Vec<Card>,
    pub corner: Corner,
    next: u64,
    handle: Option<OverlayHandle<Quick>>,
}

fn placement(corner: Corner) -> OverlayPlacement {
    let (edge, align) = match corner {
        Corner::BottomLeft => (ScreenEdge::Bottom, Align::Start),
        Corner::BottomRight => (ScreenEdge::Bottom, Align::End),
        Corner::TopLeft => (ScreenEdge::Top, Align::Start),
        Corner::TopRight => (ScreenEdge::Top, Align::End),
    };
    OverlayPlacement::Edge { edge, margin: 16.0, align, inset: 16.0 }
}

pub fn spec(s: &Settings) -> OverlaySpec<Quick> {
    OverlaySpec::new("snapr-quick-access", (WIDTH + 24.0, 220.0), view)
        .options(OverlayOptions {
            placement: Some(placement(s.quick_access_corner)),
            display: DisplayTarget::UnderPointer,
            level: OverlayLevel::Status,
            exclude_from_capture: true,
            input: OverlayInput::All,
            ..Default::default()
        })
        .sizing(ContentSizing::FitHeight)
        .max_size((WIDTH + 24.0, 900.0))
}

/// Adds a card and shows the overlay.
pub fn push(q: &OverlayHandle<Quick>, mut card: Card, s: &Settings) {
    let corner = s.quick_access_corner;
    let close_after = s.quick_access_close_after;
    let me = q.clone();
    q.set_placement(Some(placement(corner)));
    q.update(move |quick, _| {
        quick.handle = Some(me.clone());
        quick.corner = corner;
        quick.next += 1;
        card.id = quick.next;
        let id = card.id;
        quick.cards.push(card);
        // At most five cards; the oldest goes first.
        while quick.cards.len() > 5 {
            quick.cards.remove(0);
        }
        if close_after > 0 {
            schedule_close(me, id, close_after);
        }
    });
    q.show();
}

fn schedule_close(q: OverlayHandle<Quick>, id: u64, secs: u32) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(secs as u64));
        let again = q.clone();
        q.update(move |quick, _| {
            match quick.cards.iter().find(|c| c.id == id) {
                Some(c) if c.hovered => schedule_close(again, id, 2),
                Some(_) => remove(quick, id),
                None => {}
            }
        });
    });
}

fn remove(q: &mut Quick, id: u64) {
    q.cards.retain(|c| c.id != id);
    if q.cards.is_empty() && let Some(h) = &q.handle {
        h.hide();
    }
}

fn card_mut(q: &mut Quick, id: u64) -> Option<&mut Card> { q.cards.iter_mut().find(|c| c.id == id) }

fn copy(q: &mut Quick, id: u64) {
    let Some(c) = card_mut(q, id) else { return };
    let result = match &c.image {
        Some(img) => app::copy_image(img),
        None => app::copy_file(&c.file),
    };
    match result {
        Ok(()) => {
            main_do(|m, _| m.toast("Copied to the clipboard"));
            remove(q, id);
        }
        Err(e) => main_do(move |m, _| m.toast(format!("Couldn't copy: {e}"))),
    }
}

fn save(q: &mut Quick, id: u64) {
    let Some(c) = card_mut(q, id) else { return };
    let s = app::settings();
    if c.image.is_none() && s.video_quality != VideoQuality::Original {
        // Compressing takes a while, so it runs off the UI thread.
        let (file, kind, entry) = (c.file.clone(), c.kind, c.entry.clone());
        main_do(|m, _| m.toast("Compressing the recording…"));
        remove(q, id);
        std::thread::spawn(move || match save_recording(&file, &s, kind) {
            Ok(path) => {
                app::with_history(|h| h.mark_saved(&entry, &path));
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                main_do(move |m, _| m.toast(format!("Saved {name}")));
            }
            Err(e) => main_do(move |m, _| m.toast(format!("Couldn't save: {e}"))),
        });
        return;
    }
    let result = match &c.image {
        Some(img) => app::save_image(img, &s, c.kind),
        None => save_recording(&c.file, &s, c.kind),
    };
    match result {
        Ok(path) => {
            let entry = c.entry.clone();
            app::with_history(|h| h.mark_saved(&entry, &path));
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            main_do(move |m, _| m.toast(format!("Saved {name}")));
            remove(q, id);
        }
        Err(e) => main_do(move |m, _| m.toast(format!("Couldn't save: {e}"))),
    }
}

/// Saves a recording to the save folder, compressed as the settings say. Compressing takes a
/// moment, so call this off the UI thread unless compression is off.
pub fn save_recording(file: &std::path::Path, s: &Settings, kind: Kind) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(&s.save_dir)?;
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_owned();
    let stem = snapr_core::naming::file_stem(&s.file_name_template, snapr_core::naming::now(), 1, kind.label());
    let path = snapr_core::naming::unique_path(&s.save_dir, &stem, &ext);
    if s.video_quality == VideoQuality::Original || compress(file, &path, kind, s.video_quality).is_err() {
        std::fs::copy(file, &path)?;
    }
    Ok(path)
}

/// Re-encodes a recording at `quality`, keeping its format, size and frame rate. Fails, leaving
/// nothing at `out`, when that wouldn't make the file smaller.
fn compress(file: &std::path::Path, out: &std::path::Path, kind: Kind, quality: VideoQuality) -> Result<(), String> {
    let format = if kind == Kind::Gif { snapr_video::Format::Gif } else { snapr_video::Format::Mp4 };
    let edit = snapr_video::Edit::new(snapr_video::VideoReader::open(file).map_err(|e| e.to_string())?.info().duration);
    let opts = snapr_video::ExportOptions { quality, ..snapr_video::ExportOptions::original(format) };
    let r = snapr_video::export(file, &edit, &opts, out, &mut |_| {}, &std::sync::atomic::AtomicBool::new(false)).map_err(|e| e.to_string())?;
    let before = std::fs::metadata(file).map(|m| m.len()).unwrap_or(u64::MAX);
    if r.bytes >= before {
        let _ = std::fs::remove_file(out);
        return Err("no smaller".into());
    }
    Ok(())
}

fn edit(q: &mut Quick, id: u64) {
    let Some(c) = card_mut(q, id) else { return };
    match &c.image {
        Some(img) => {
            app::edit(img.clone(), c.scale, Some(c.entry.clone()));
            remove(q, id);
        }
        None => {
            crate::video_editor::edit(c.file.clone(), Some(c.entry.clone()));
            remove(q, id);
        }
    }
}

fn pin_card(q: &mut Quick, id: u64) {
    let Some(c) = card_mut(q, id) else { return };
    if let Some(img) = &c.image {
        pin::open(img.clone(), c.scale, None);
        remove(q, id);
    }
}

pub(crate) fn view(q: &Quick, _: &mut Cx<Quick>) -> El {
    let mut stack = col().key("quick").w(WIDTH + 24.0).padding(12.0).gap(12.0);
    let bottom = matches!(q.corner, Corner::BottomLeft | Corner::BottomRight);
    let order: Vec<&Card> = if bottom { q.cards.iter().collect() } else { q.cards.iter().rev().collect() };
    for c in order {
        stack = stack.child(card(c));
    }
    stack
}

fn card(c: &Card) -> El {
    let p = ui::hud();
    let id = c.id;
    let h = (WIDTH * c.size.1 as f32 / c.size.0.max(1) as f32).clamp(96.0, 200.0);
    let file = c.file.clone();
    let mut body = el()
        .key(format!("card-{id}"))
        .w(WIDTH)
        .h(h)
        .radius(radius::LG)
        .clip_rounded(radius::LG)
        .fill(Color::srgb(0x10_11_14))
        .border(1.0, p.border)
        .shadow(8.0, 24.0, Color::srgba(0x00_00_00_80))
        .child(el().key("thumb").w(WIDTH).h(h).pixels_fit(&c.thumb, SurfaceFit::Fill))
        .on_hover_change(move |q: &mut Quick, inside: bool, _: &mut Tx| {
            if let Some(c) = card_mut(q, id) {
                c.hovered = inside;
            }
        })
        .drag_out(move |_: &Quick| Some(DragItem::new().file(file.clone())))
        .on_press(move |q: &mut Quick, _: &mut Tx| edit(q, id));

    if let Some(d) = c.duration {
        body = body.child(
            row().key("dur").absolute(8.0, h - 30.0).h(22.0).px(8.0).gap(4.0).center().radius(11.0)
                .fill(Color::srgba(0x00_00_00_A0))
                .child(icon(&icons::PLAY, 10.0).color(Color::WHITE))
                .child(text(format!("{} · {}", c.kind.label(), ui::clock(d.as_secs()))).font(ui::SMALL).color(Color::WHITE)),
        );
    }

    if c.hovered {
        let corner_btn = |key: &'static str, glyph: &'static rune::Icon, tip: &str| {
            el().key(key).role("button").label(tip).size(26.0, 26.0).center().radius(13.0)
                .fill(Color::srgba(0x1A_1B_20_E6)).hover(Color::srgba(0x33_35_3D_F2))
                .child(icon(glyph, 14.0).color(Color::WHITE))
        };
        let wide_btn = |key: &'static str, label: &str| {
            row().key(key).role("button").label(label).w(96.0).h(30.0).center().radius(15.0)
                .fill(Color::srgba(0xFF_FF_FF_EB)).hover(Color::WHITE)
                .child(text(label).font(ui::LABEL).color(Color::srgb(0x15_16_1A)))
        };
        body = body
            .child(el().key("veil").absolute(0.0, 0.0).size(WIDTH, h).fill(Color::srgba(0x00_00_00_66)))
            .child(
                col().key("mid").absolute(WIDTH / 2.0 - 48.0, h / 2.0 - 34.0).gap(8.0)
                    .child(wide_btn("copy", "Copy").on_press(move |q: &mut Quick, _: &mut Tx| copy(q, id)))
                    .child(wide_btn("save", "Save").on_press(move |q: &mut Quick, _: &mut Tx| save(q, id))),
            )
            .child(corner_btn("close", &icons::CLOSE, "Close").absolute(6.0, 6.0).on_press(move |q: &mut Quick, _: &mut Tx| remove(q, id)));
        if c.image.is_some() {
            body = body
                .child(corner_btn("edit", &icons::EDIT, "Annotate").absolute(WIDTH - 32.0, 6.0).on_press(move |q: &mut Quick, _: &mut Tx| edit(q, id)))
                .child(corner_btn("pin", &icons::PIN, "Pin").absolute(WIDTH - 32.0, h - 32.0).on_press(move |q: &mut Quick, _: &mut Tx| pin_card(q, id)));
        } else {
            let f = c.file.clone();
            body = body
                .child(corner_btn("edit", &icons::EDIT, "Edit video").absolute(WIDTH - 32.0, 6.0).on_press(move |q: &mut Quick, _: &mut Tx| edit(q, id)))
                .child(corner_btn("open", &icons::OPEN, "Open in player").absolute(WIDTH - 32.0, h - 32.0).on_press(move |_: &mut Quick, _: &mut Tx| {
                    let _ = rune::open_path(&f);
                }));
        }
        if let Some(saved) = c.saved.clone() {
            body = body.child(corner_btn("reveal", &icons::FOLDER, "Show in folder").absolute(6.0, h - 32.0).on_press(move |_: &mut Quick, _: &mut Tx| {
                let _ = rune::reveal_path(&saved);
            }));
        }
    }
    body
}

// ---------------------------------------------------------------------------------------------
// Toast

#[derive(Default)]
pub struct Toast {
    pub message: String,
    shown_at: Option<std::time::Instant>,
    handle: Option<OverlayHandle<Toast>>,
}

impl Toast {
    pub fn show(&mut self, message: String) {
        self.message = message;
        self.shown_at = Some(std::time::Instant::now());
    }
    /// Hides the toast once it has been up long enough; a newer message restarts the clock.
    pub fn expire(&mut self) -> bool {
        if self.shown_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(2500)) {
            self.shown_at = None;
            if let Some(h) = &self.handle {
                h.hide();
            }
            return true;
        }
        false
    }
}

pub fn toast_spec() -> OverlaySpec<Toast> {
    OverlaySpec::new("snapr-toast", (420.0, 44.0), toast_view)
        .options(OverlayOptions {
            placement: Some(OverlayPlacement::Edge { edge: ScreenEdge::Bottom, margin: 72.0, align: Align::Center, inset: 0.0 }),
            display: DisplayTarget::UnderPointer,
            level: OverlayLevel::AboveStatus,
            exclude_from_capture: true,
            input: OverlayInput::None,
            ..Default::default()
        })
}

/// Gives the toast its own handle so it can hide itself.
pub fn attach_toast(handle: &OverlayHandle<Toast>) {
    let h = handle.clone();
    handle.update(move |t, _| t.handle = Some(h));
}

fn toast_view(t: &Toast, _: &mut Cx<Toast>) -> El {
    let p = ui::hud();
    row().key("toast-wrap").w(420.0).h(44.0).center().child(
        row().key("toast")
            .h(36.0)
            .px(16.0)
            .gap(8.0)
            .center()
            .radius(18.0)
            .fill(Color::srgba(0x1A_1B_20_F2))
            .border(1.0, p.border)
            .shadow(4.0, 16.0, p.shadow)
            .child(icon(&icons::CHECK, 14.0).color(p.accent))
            .child(text(t.message.clone()).font(ui::LABEL).color(p.text)),
    )
}
