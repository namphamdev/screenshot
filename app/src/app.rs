//! The background app: settings, history, global shortcuts, the tray menu, and the flow from a
//! capture to the clipboard, disk and Quick Access. Every window and overlay talks to it through
//! [`main_do`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use image::RgbaImage;
use rune::{AppHandle, ShortcutId, Tray, Tx};
use snapr_core::{Action, Settings};
use snapr_history::{History, Kind};

use crate::{editor, history_win, picker, pin, quick, record, scroll, settings_win, tray};

static APP: OnceLock<AppHandle<Main>> = OnceLock::new();
static SETTINGS: OnceLock<Mutex<Settings>> = OnceLock::new();
static HISTORY: Mutex<Option<History>> = Mutex::new(None);
static SHORTCUT_IDS: Mutex<Vec<(Action, ShortcutId)>> = Mutex::new(Vec::new());

/// Runs `f` on the app's state, on the UI thread.
pub fn main_do(f: impl FnOnce(&mut Main, &mut Tx) + Send + 'static) {
    if let Some(app) = APP.get() {
        app.update(f);
    }
}

pub fn app() -> Option<&'static AppHandle<Main>> { APP.get() }

/// A copy of the current settings.
pub fn settings() -> Settings {
    SETTINGS.get_or_init(|| Mutex::new(Settings::default())).lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Changes the settings and writes them to disk.
pub fn update_settings(f: impl FnOnce(&mut Settings)) {
    let lock = SETTINGS.get_or_init(|| Mutex::new(Settings::default()));
    let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut s);
    s.sanitize();
    if let Err(e) = s.save(&snapr_core::paths::settings_file()) {
        log::warn!("couldn't save settings: {e}");
    }
}

/// Runs `f` on the capture history. History off keeps items in a temporary folder instead, so
/// Quick Access, the editor and drag and drop still have a file to work with.
pub fn with_history<R>(f: impl FnOnce(&mut History) -> R) -> Option<R> {
    let mut guard = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let dir = if settings().history_enabled {
            snapr_core::paths::history_dir()
        } else {
            std::env::temp_dir().join("snapr-history")
        };
        match History::open(dir) {
            Ok(h) => *guard = Some(h),
            Err(e) => {
                log::error!("couldn't open history: {e}");
                return None;
            }
        }
    }
    guard.as_mut().map(f)
}

/// Forget the open history so the next use reopens it (after the history setting changes).
pub fn reopen_history() { *HISTORY.lock().unwrap_or_else(|e| e.into_inner()) = None; }

/// The most recent capture.
#[derive(Clone)]
pub struct Last {
    pub image: Arc<RgbaImage>,
    pub scale: f32,
}

pub struct Main {
    pub last: Option<Last>,
    pub quick: Option<rune::OverlayHandle<quick::Quick>>,
    pub pickers: Vec<rune::OverlayHandle<picker::Picker>>,
    pub recording: Option<record::Session>,
    pub scrolling: Option<scroll::Session>,
    pub toast: Option<rune::OverlayHandle<quick::Toast>>,
    pub tray: Arc<Mutex<Option<Tray>>>,
    /// We hid the desktop icons for a capture and owe the user their icons back.
    pub icons_hidden_for_capture: bool,
    pub editors: u32,
    pub history_window: Option<rune::WindowHandle>,
    pub settings_window: Option<rune::WindowHandle>,
}

impl Main {
    pub fn new() -> Self {
        Main {
            last: None,
            quick: None,
            pickers: Vec::new(),
            recording: None,
            scrolling: None,
            toast: None,
            tray: Arc::new(Mutex::new(None)),
            icons_hidden_for_capture: false,
            editors: 0,
            history_window: None,
            settings_window: None,
        }
    }

    pub fn busy(&self) -> bool { !self.pickers.is_empty() || self.recording.is_some() || self.scrolling.is_some() }

    /// Shows a short message near the bottom of the screen.
    pub fn toast(&mut self, message: impl Into<String>) {
        let message = message.into();
        log::info!("{message}");
        if let Some(t) = &self.toast {
            let m = message.clone();
            t.update(move |t, _| t.show(m));
            t.show();
            let handle = t.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(2600));
                handle.update_if(|t, _| t.expire());
            });
        }
    }
}

/// Starts the app: loads settings, prunes history, registers shortcuts and the tray, and runs.
pub fn run() {
    let mut loaded = Settings::load_or_default(&snapr_core::paths::settings_file());
    loaded.sanitize();
    let _ = SETTINGS.set(Mutex::new(loaded.clone()));
    if loaded.history_enabled && loaded.history_keep_days > 0 {
        std::thread::spawn(move || {
            if let Some(Ok(n)) = with_history(|h| h.prune(loaded.history_keep_days)) && n > 0 {
                log::info!("removed {n} old history items");
            }
        });
    }

    let spec = rune::AppSpec::<Main> {
        fonts: crate::FONTS,
        ..rune::AppSpec::new("Snapr", (10.0, 10.0), Main::new, |_, _| rune::el())
    };
    // The app owns its command line: macOS may pass launch flags Rune's tooling doesn't know.
    let mut app = rune::App::new(spec).args(Vec::new()).windowless().keep_running().accessory();
    let handle = app.handle();
    let _ = APP.set(handle.clone());

    let q = app.overlay(quick::spec(&settings()), quick::Quick::default());
    let toast = app.overlay(quick::toast_spec(), quick::Toast::default());
    {
        let (q, toast) = (q.clone(), toast.clone());
        quick::attach_toast(&toast);
        handle.update(move |m, _| {
            m.quick = Some(q);
            m.toast = Some(toast);
        });
    }
    handle.update(|m, _| {
        register_shortcuts(m);
        tray::install(m);
        if !snapr_capture::has_permission() {
            snapr_capture::request_permission();
        }
    });
    app.run();
    if let Some(app) = APP.get() {
        app.update(|m, _| drop(m.tray.lock().unwrap_or_else(|e| e.into_inner()).take()));
    }
}

/// (Re-)registers every global shortcut from the settings.
pub fn register_shortcuts(_: &mut Main) {
    let Some(app) = APP.get() else { return };
    let mut ids = SHORTCUT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    for (_, id) in ids.drain(..) {
        let _ = app.unregister_shortcut(id);
    }
    let s = settings();
    for action in Action::ALL {
        let Some(accel) = s.shortcut(action) else { continue };
        let Ok(shortcut) = accel.parse::<rune::Shortcut>() else {
            log::warn!("bad shortcut {accel:?} for {}", action.id());
            continue;
        };
        match app.register_shortcut(shortcut, move |m: &mut Main, tx: &mut Tx| perform(m, action, tx)) {
            Ok(id) => ids.push((action, id)),
            Err(e) => log::warn!("couldn't register {accel} for {}: {e:?}", action.label()),
        }
    }
}

/// Changes one action's shortcut: registers the new chord (so a conflict is reported right
/// away), drops the old one and saves the setting. `None` clears it.
pub fn rebind(action: Action, next: Option<&rune::Shortcut>) -> Result<(), rune::ShortcutError> {
    let app = APP.get().ok_or(rune::ShortcutError::NotRunning)?;
    let mut ids = SHORTCUT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    let old = ids.iter().position(|(a, _)| *a == action).map(|i| ids.remove(i).1);
    if let Some(old) = old {
        let _ = app.unregister_shortcut(old);
    }
    let registered = next.map(|s| app.register_shortcut(s.clone(), move |m: &mut Main, tx: &mut Tx| perform(m, action, tx))).transpose();
    match registered {
        Ok(new) => {
            if let Some(id) = new {
                ids.push((action, id));
            }
            drop(ids);
            update_settings(|s| s.set_shortcut(action, next.map(|s| s.to_string())));
            Ok(())
        }
        Err(e) => {
            // Put the old chord back.
            if old.is_some()
                && let Some(prev) = settings().shortcut(action).and_then(|a| a.parse::<rune::Shortcut>().ok())
                && let Ok(id) = app.register_shortcut(prev, move |m: &mut Main, tx: &mut Tx| perform(m, action, tx))
            {
                ids.push((action, id));
            }
            Err(e)
        }
    }
}

/// Does what an action asks: from a shortcut, the tray menu or a button.
pub fn perform(m: &mut Main, action: Action, _tx: &mut Tx) {
    if let Some(rec) = &m.recording
        && matches!(action, Action::RecordVideo | Action::RecordGif)
    {
        // The record shortcut a second time stops the recording.
        let _ = rec;
        record::stop(m);
        return;
    }
    if m.busy() && action.uses_picker() {
        return;
    }
    match action {
        Action::AllInOne => picker::open(m, picker::Mode::AllInOne),
        Action::CaptureArea => picker::open(m, picker::Mode::Area),
        Action::CaptureWindow => picker::open(m, picker::Mode::Window),
        Action::CaptureFullscreen => picker::open(m, picker::Mode::Fullscreen),
        Action::CaptureText => picker::open(m, picker::Mode::Text),
        Action::ScrollingCapture => picker::open(m, picker::Mode::Scroll),
        Action::SelfTimer => picker::open(m, picker::Mode::Timer),
        Action::RecordVideo => picker::open(m, picker::Mode::Record(snapr_record::Format::Mp4)),
        Action::RecordGif => picker::open(m, picker::Mode::Record(snapr_record::Format::Gif)),
        Action::CapturePreviousArea => capture_previous(m),
        Action::PinLastCapture => match &m.last {
            Some(last) => pin::open(last.image.clone(), last.scale, None),
            None => m.toast("Nothing captured yet"),
        },
        Action::ToggleDesktopIcons => {
            if snapr_platform::desktop_icons::SUPPORTED {
                let shown = snapr_platform::desktop_icons::toggle();
                m.toast(if shown { "Desktop icons shown" } else { "Desktop icons hidden" });
            } else {
                m.toast("Hiding desktop icons isn't supported here");
            }
        }
        Action::OpenHistory => history_win::open(m),
        Action::OpenSettings => settings_win::open(m),
    }
}

fn capture_previous(m: &mut Main) {
    let Some(rect) = settings().previous_area else {
        m.toast("Capture an area first");
        return;
    };
    std::thread::spawn(move || match snapr_capture::capture_rect(rect) {
        Ok(img) => {
            let scale = (img.width() as f64 / rect.w.max(1.0)) as f32;
            deliver(img, Kind::Screenshot, scale);
        }
        Err(e) => main_do(move |m, _| m.toast(format!("Capture failed: {e}"))),
    });
}

/// Hides desktop icons for the length of a capture when the user asked for that.
pub fn hide_icons_for_capture(m: &mut Main) {
    if settings().hide_desktop_icons_while_capturing
        && snapr_platform::desktop_icons::visible() == Some(true)
        && snapr_platform::desktop_icons::set_visible(false)
    {
        m.icons_hidden_for_capture = true;
    }
}

pub fn restore_icons(m: &mut Main) {
    if std::mem::take(&mut m.icons_hidden_for_capture) {
        snapr_platform::desktop_icons::set_visible(true);
    }
}

/// Finishes a capture on a worker thread: history, clipboard, disk, sound, then Quick Access.
pub fn deliver(image: RgbaImage, kind: Kind, scale: f32) {
    let s = settings();
    let image = if s.downscale_retina && scale > 1.25 {
        let (w, h) = ((image.width() as f32 / scale).round() as u32, (image.height() as f32 / scale).round() as u32);
        image::imageops::resize(&image, w.max(1), h.max(1), image::imageops::FilterType::Lanczos3)
    } else {
        image
    };
    let scale = if s.downscale_retina { 1.0 } else { scale };
    if s.play_sound {
        snapr_platform::play_capture_sound();
    }
    let image = Arc::new(image);
    let entry = with_history(|h| h.add_image(&image, kind)).and_then(|r| r.map_err(|e| log::error!("history: {e}")).ok());
    if s.copy_after_capture && let Err(e) = copy_image(&image) {
        log::warn!("copy failed: {e}");
    }
    let mut saved = None;
    if s.save_after_capture {
        match save_image(&image, &s, kind) {
            Ok(path) => {
                if let Some(e) = &entry {
                    with_history(|h| h.mark_saved(&e.id, &path));
                }
                saved = Some(path);
            }
            Err(e) => log::warn!("save failed: {e}"),
        }
    }
    let file = entry.as_ref().and_then(|e| with_history(|h| h.item_path(e)));
    let card = match (&entry, file) {
        (Some(e), Some(file)) if s.show_quick_access => {
            Some(quick::Card::image(image.clone(), scale, e.id.clone(), kind, file, saved.clone()))
        }
        _ => None,
    };
    let last = Last { image, scale };
    main_do(move |m, _| {
        restore_icons(m);
        m.last = Some(last);
        if let (Some(card), Some(q)) = (card, &m.quick) {
            quick::push(q, card, &s);
        } else if s.copy_after_capture {
            m.toast("Copied to the clipboard");
        } else if let Some(path) = saved {
            m.toast(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
        }
    });
}

/// Puts an image on the clipboard.
pub fn copy_image(img: &RgbaImage) -> Result<(), String> {
    let clip = rune::ClipboardImage::from_rgba(img.width(), img.height(), img.as_raw()).ok_or("image too large")?;
    rune::clipboard::clipboard_write_formats(rune::ClipboardOffer::new().image(&clip)).map_err(|e| format!("{e:?}"))
}

/// Puts text on the clipboard.
pub fn copy_text(text: &str) -> Result<(), String> {
    rune::clipboard::clipboard_write_formats(rune::ClipboardOffer::new().text(text)).map_err(|e| format!("{e:?}"))
}

/// Puts a file (a recording) on the clipboard.
pub fn copy_file(path: &Path) -> Result<(), String> {
    rune::clipboard::clipboard_write_formats(rune::ClipboardOffer::new().files([path.to_path_buf()])).map_err(|e| format!("{e:?}"))
}

/// Saves an image to the save folder in the chosen format, with a unique name.
pub fn save_image(img: &RgbaImage, s: &Settings, kind: Kind) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(&s.save_dir)?;
    let stem = snapr_core::naming::file_stem(&s.file_name_template, snapr_core::naming::now(), next_counter(), kind.label());
    let path = snapr_core::naming::unique_path(&s.save_dir, &stem, s.format.extension());
    write_image(img, &path, s)?;
    Ok(path)
}

/// Writes an image to `path`, choosing the encoder from the extension.
pub fn write_image(img: &RgbaImage, path: &Path, s: &Settings) -> std::io::Result<()> {
    let err = |e: image::ImageError| std::io::Error::other(e.to_string());
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    match ext.as_str() {
        "jpg" | "jpeg" => {
            let rgb = image::DynamicImage::ImageRgba8(img.clone()).to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(file, s.jpeg_quality).encode_image(&rgb).map_err(err)
        }
        "webp" => image::codecs::webp::WebPEncoder::new_lossless(file).encode(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8).map_err(err),
        _ => image::codecs::png::PngEncoder::new(file).write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8).map_err(err),
    }
}

use image::ImageEncoder;

fn next_counter() -> u32 {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Opens the editor on a history item or a fresh image.
pub fn edit(image: Arc<RgbaImage>, scale: f32, entry: Option<String>) {
    main_do(move |m, _| {
        m.editors += 1;
        editor::open(image, scale, entry, m.editors);
    });
}
