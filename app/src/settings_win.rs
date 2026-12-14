//! The settings window: a sidebar of pages with every option, and a shortcut recorder for
//! each global shortcut. Every change is saved straight away.

use rune::tok::{radius, space};
use rune::{
    AppSpec, Color, Cx, El, FileDialogOptions, ScrollSpec, Shortcut, ShortcutError, TextEdit, Tx, WindowSpec, col, el,
    icon, row, text, text_input,
};
use rune_kit::{Kit, ShortcutRecorder, ShortcutRecorderState, shortcut_error_message};
use snapr_core::settings::{Corner, ImageFormat, Theme};
use snapr_core::{Action, Settings, VideoQuality};

use crate::app::{self, Main, main_do};
use crate::{icons, tray, ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    General,
    Capture,
    QuickAccess,
    Recording,
    History,
    Shortcuts,
    About,
}

impl Page {
    const ALL: [Page; 7] = [Page::General, Page::Capture, Page::QuickAccess, Page::Recording, Page::History, Page::Shortcuts, Page::About];

    fn label(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Capture => "Capture",
            Page::QuickAccess => "Quick Access",
            Page::Recording => "Recording",
            Page::History => "History",
            Page::Shortcuts => "Shortcuts",
            Page::About => "About",
        }
    }

    fn icon(self) -> &'static rune::Icon {
        match self {
            Page::General => &icons::GEAR,
            Page::Capture => &icons::AREA,
            Page::QuickAccess => &icons::DISPLAY,
            Page::Recording => &icons::RECORD,
            Page::History => &icons::CLOCK,
            Page::Shortcuts => &icons::TEXT,
            Page::About => &icons::CAMERA,
        }
    }
}

pub struct SettingsWin {
    pub s: Settings,
    pub page: Page,
    pub recorders: Vec<ShortcutRecorderState>,
    pub template: TextEdit,
    pub login_note: Option<String>,
}

impl SettingsWin {
    pub fn load() -> Self {
        let s = app::settings();
        let recorders = Action::ALL.iter().map(|a| ShortcutRecorderState::new(s.shortcut(*a).and_then(|x| x.parse::<Shortcut>().ok()))).collect();
        let template = TextEdit::new(s.file_name_template.clone());
        SettingsWin { s, page: Page::General, recorders, template, login_note: None }
    }

    fn set(&mut self, f: impl FnOnce(&mut Settings)) {
        app::update_settings(f);
        self.s = app::settings();
    }
}

/// Opens the settings window, or brings it forward.
pub fn open(m: &mut Main) {
    if let Some(h) = &m.settings_window
        && !h.is_closed()
    {
        crate::dock::track(h.clone());
        h.show();
        h.focus();
        return;
    }
    let spec = AppSpec {
        fonts: crate::FONTS,
        poll: Some(poll),
        min_size: Some((680.0, 480.0)),
        ..AppSpec::without_init("Snapr Settings", (780.0, 560.0), view)
    };
    let handle = rune::open_window(WindowSpec::new("snapr-settings", spec).state(SettingsWin::load()));
    crate::dock::track(handle.clone());
    m.settings_window = Some(handle);
}

/// Saves the file name template as it is typed.
fn poll(w: &mut SettingsWin, _: f64, _: &mut Tx) -> bool {
    if w.template.text != w.s.file_name_template && !w.template.text.trim().is_empty() {
        let t = w.template.text.clone();
        w.set(|s| s.file_name_template = t);
        return true;
    }
    false
}

pub fn view(w: &SettingsWin, cx: &mut Cx<SettingsWin>) -> El {
    let dark = ui::theme_dark(cx.system_dark());
    let p = ui::pal(dark);
    let (ww, wh) = cx.window_size();

    let mut side = col().key("sidebar").w(196.0).padding(space::S3).gap(2.0).fill(p.panel).border(1.0, p.border)
        .child(
            row().key("brand").h(44.0).px(space::S2).gap(space::S2).center_y()
                .child(el().size(26.0, 26.0).radius(7.0).fill(p.accent).center().child(icon(&icons::CAMERA, 15.0).color(Color::WHITE)))
                .child(text("Snapr").font(ui::SECTION).color(p.text)),
        );
    for page in Page::ALL {
        let on = w.page == page;
        side = side.child(
            row().key(format!("page-{page:?}")).role("tab").checked(on).label(page.label())
                .h(32.0).px(space::S2).gap(space::S2).center_y().radius(radius::MD)
                .fill(if on { p.raised } else { Color::TRANSPARENT })
                .hover(if on { p.raised } else { p.hover })
                .on_press(move |w: &mut SettingsWin, _: &mut Tx| w.page = page)
                .child(icon(page.icon(), 15.0).color(if on { p.accent } else { p.muted }))
                .child(text(page.label()).font(ui::LABEL).color(if on { p.text } else { p.muted })),
        );
    }

    let content = match w.page {
        Page::General => general(w, p),
        Page::Capture => capture(w, p),
        Page::QuickAccess => quick_access(w, p),
        Page::Recording => recording(w, p),
        Page::History => history(w, p),
        Page::Shortcuts => shortcuts(w, p),
        Page::About => about(p),
    };

    row()
        .key("settings")
        .w(ww)
        .h(wh)
        .fill(p.bg)
        .child(side)
        .child(
            col().key("content").grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).padding(space::S6).gap(20.0)
                .child(text(w.page.label()).font(ui::TITLE).color(p.text))
                .child(content),
        )
}

// ---------------------------------------------------------------------------------------------
// Building blocks

fn group(p: ui::Pal, key: &str, rows: Vec<El>) -> El {
    let mut g = col().key(key.to_owned()).radius(radius::LG).fill(p.panel).border(1.0, p.border).clip_rounded(radius::LG);
    let n = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        g = g.child(r);
        if i + 1 < n {
            g = g.child(el().h(1.0).w_full().fill(p.border));
        }
    }
    g
}

fn setting(p: ui::Pal, key: &str, title: &str, help: Option<&str>, control: El) -> El {
    let mut words = col().key("words").gap(2.0).grow(1.0).child(text(title).font(ui::BODY).color(p.text));
    if let Some(h) = help {
        words = words.child(text(h).font(ui::SMALL).color(p.muted));
    }
    row().key(key.to_owned()).min_h(48.0).px(16.0).py(space::S2).gap(16.0).center_y().child(words).child(control)
}

fn toggle(p: ui::Pal, key: &'static str, title: &str, help: Option<&str>, on: bool, f: fn(&mut Settings)) -> El {
    setting(p, key, title, help, ui::switch(p, format!("{key}-switch"), on).label(title).on_press(move |w: &mut SettingsWin, _: &mut Tx| w.set(f)))
}

fn choice<T: Copy + PartialEq + 'static>(
    p: ui::Pal,
    key: &'static str,
    title: &str,
    help: Option<&str>,
    options: &'static [(T, &'static str)],
    current: T,
    f: fn(&mut Settings, T),
) -> El {
    let labels: Vec<&str> = options.iter().map(|(_, l)| *l).collect();
    let sel = options.iter().position(|(v, _)| *v == current).unwrap_or(0);
    setting(
        p,
        key,
        title,
        help,
        ui::segmented(p, &format!("{key}-seg"), &labels, sel, move |w: &mut SettingsWin, i, _| {
            let v = options[i].0;
            w.set(|s| f(s, v));
        }),
    )
}

// ---------------------------------------------------------------------------------------------
// Pages

static FORMATS: [(ImageFormat, &str); 3] = [(ImageFormat::Png, "PNG"), (ImageFormat::Jpeg, "JPEG"), (ImageFormat::Webp, "WebP")];
static QUALITY: [(u8, &str); 4] = [(60, "60"), (75, "75"), (85, "85"), (95, "95")];
static THEMES: [(Theme, &str); 3] = [(Theme::System, "System"), (Theme::Light, "Light"), (Theme::Dark, "Dark")];
static COMPRESSION: [(VideoQuality, &str); 4] = [
    (VideoQuality::Original, "Original"),
    (VideoQuality::High, "High"),
    (VideoQuality::Medium, "Medium"),
    (VideoQuality::Low, "Low"),
];
static TIMERS: [(u32, &str); 3] = [(3, "3 s"), (5, "5 s"), (10, "10 s")];
static CORNERS: [(Corner, &str); 4] = [
    (Corner::BottomLeft, "Bottom left"),
    (Corner::BottomRight, "Bottom right"),
    (Corner::TopLeft, "Top left"),
    (Corner::TopRight, "Top right"),
];
static CLOSE_AFTER: [(u32, &str); 4] = [(0, "Never"), (5, "5 s"), (10, "10 s"), (30, "30 s")];
static FPS: [(u32, &str); 4] = [(15, "15"), (24, "24"), (30, "30"), (60, "60")];
static GIF_FPS: [(u32, &str); 3] = [(10, "10"), (15, "15"), (20, "20")];
static GIF_WIDTH: [(u32, &str); 4] = [(480, "480"), (640, "640"), (800, "800"), (1024, "1024")];
static KEEP: [(u32, &str); 5] = [(1, "1 day"), (7, "1 week"), (30, "1 month"), (90, "3 months"), (0, "Forever")];

fn general(w: &SettingsWin, p: ui::Pal) -> El {
    let s = &w.s;
    let folder = setting(
        p,
        "folder",
        "Save to",
        Some(&s.save_dir.display().to_string()),
        row().key("folder-buttons").gap(space::S2)
            .child(ui::button(p, "folder-show", "Show", false).on_press(|w: &mut SettingsWin, _: &mut Tx| {
                let _ = std::fs::create_dir_all(&w.s.save_dir);
                let _ = rune::open_path(&w.s.save_dir);
            }))
            .child(ui::button(p, "folder-choose", "Choose…", false).on_press(|w: &mut SettingsWin, tx: &mut Tx| {
                let options = FileDialogOptions { title: "Save screenshots to".into(), directory: Some(w.s.save_dir.clone()), ..Default::default() };
                tx.open_folder(options, |w: &mut SettingsWin, r, _: &mut Tx| {
                    if let Ok(Some(dir)) = r {
                        w.set(|s| s.save_dir = dir);
                    }
                });
            })),
    );
    let template = setting(
        p,
        "template",
        "File name",
        Some("{date}, {time}, {n} and {kind} are filled in."),
        text_input(&w.template, ui::BODY).key("template-field").label("File name").w(240.0).px(space::S2).py(5.0)
            .radius(radius::MD).fill(p.raised).border(1.0, p.border).color(p.text)
            .on_edit(|w: &mut SettingsWin| &mut w.template),
    );
    let mut saving = vec![
        folder,
        template,
        choice(p, "format", "Format", None, &FORMATS, s.format, |s, v| s.format = v),
    ];
    if s.format == ImageFormat::Jpeg {
        saving.push(choice(p, "quality", "JPEG quality", None, &QUALITY, s.jpeg_quality, |s, v| s.jpeg_quality = v));
    }
    saving.push(toggle(p, "retina", "Save Retina captures at 1x", Some("Halves the pixel size of captures from high-density screens."), s.downscale_retina, |s| s.downscale_retina = !s.downscale_retina));

    let after = vec![
        toggle(p, "copy", "Copy to the clipboard", None, s.copy_after_capture, |s| s.copy_after_capture = !s.copy_after_capture),
        toggle(p, "save", "Save to the folder", None, s.save_after_capture, |s| s.save_after_capture = !s.save_after_capture),
        toggle(p, "quick", "Show Quick Access", Some("A thumbnail in the corner to copy, save, annotate, pin or drag."), s.show_quick_access, |s| s.show_quick_access = !s.show_quick_access),
        toggle(p, "sound", "Play a sound", None, s.play_sound, |s| s.play_sound = !s.play_sound),
    ];

    let login = setting(
        p,
        "login",
        "Open at login",
        w.login_note.as_deref(),
        ui::switch(p, "login-switch", s.launch_at_login).label("Open at login").on_press(|w: &mut SettingsWin, _: &mut Tx| {
            let on = !w.s.launch_at_login;
            match rune::set_login_item(on) {
                Ok(status) => {
                    w.login_note = (status == rune::LoginItemStatus::RequiresApproval).then(|| "Waiting for approval in the system settings.".to_owned());
                    w.set(|s| s.launch_at_login = on);
                }
                Err(e) => w.login_note = Some(format!("Couldn't change it: {e:?}")),
            }
        }),
    );
    let app_rows = vec![login, choice(p, "theme", "Appearance", None, &THEMES, s.theme, |s, v| s.theme = v)];

    col().key("general").gap(16.0)
        .child(section_title(p, "Saving"))
        .child(group(p, "saving", saving))
        .child(section_title(p, "After capture"))
        .child(group(p, "after", after))
        .child(section_title(p, "App"))
        .child(group(p, "app-rows", app_rows))
}

fn section_title(p: ui::Pal, t: &str) -> El { text(t).font(ui::LABEL).color(p.muted).pl(space::S1) }

fn capture(w: &SettingsWin, p: ui::Pal) -> El {
    let s = &w.s;
    let mut rows = vec![
        toggle(p, "magnifier", "Show the magnifier", Some("A zoomed view of the pixels under the pointer while selecting."), s.show_magnifier, |s| s.show_magnifier = !s.show_magnifier),
        toggle(p, "crosshair", "Show crosshair lines", None, s.show_crosshair, |s| s.show_crosshair = !s.show_crosshair),
        toggle(p, "shadow", "Window shadow", Some("Adds a soft shadow around window captures."), s.window_shadow, |s| s.window_shadow = !s.window_shadow),
        choice(p, "timer", "Self-timer", None, &TIMERS, s.self_timer_seconds, |s, v| s.self_timer_seconds = v),
    ];
    if snapr_platform::desktop_icons::SUPPORTED {
        rows.push(toggle(
            p,
            "icons",
            "Hide desktop icons while capturing",
            Some(if cfg!(target_os = "macos") { "Finder restarts briefly to hide and show them." } else { "Hides them for the capture and shows them again after." }),
            s.hide_desktop_icons_while_capturing,
            |s| s.hide_desktop_icons_while_capturing = !s.hide_desktop_icons_while_capturing,
        ));
    }
    group(p, "capture", rows)
}

fn quick_access(w: &SettingsWin, p: ui::Pal) -> El {
    let s = &w.s;
    group(
        p,
        "quick-access",
        vec![
            toggle(p, "quick2", "Show Quick Access after a capture", None, s.show_quick_access, |s| s.show_quick_access = !s.show_quick_access),
            choice(p, "corner", "Position", None, &CORNERS, s.quick_access_corner, |s, v| s.quick_access_corner = v),
            choice(p, "close-after", "Close automatically", None, &CLOSE_AFTER, s.quick_access_close_after, |s, v| s.quick_access_close_after = v),
        ],
    )
}

fn recording(w: &SettingsWin, p: ui::Pal) -> El {
    let s = &w.s;
    col().key("recording").gap(16.0)
        .child(section_title(p, "Video"))
        .child(group(p, "video", vec![
            choice(p, "fps", "Frame rate", None, &FPS, s.record_fps, |s, v| s.record_fps = v),
            toggle(p, "cursor", "Show the pointer", None, s.record_show_cursor, |s| s.record_show_cursor = !s.record_show_cursor),
            toggle(p, "countdown", "Count down before recording", Some("3, 2, 1, then recording starts."), s.record_countdown, |s| s.record_countdown = !s.record_countdown),
        ]))
        .child(section_title(p, "GIF"))
        .child(group(p, "gif", vec![
            choice(p, "gif-fps", "Frame rate", None, &GIF_FPS, s.gif_fps, |s, v| s.gif_fps = v),
            choice(p, "gif-width", "Largest width", Some("Wider recordings are scaled down to keep files small."), &GIF_WIDTH, s.gif_max_width, |s, v| s.gif_max_width = v),
        ]))
        .child(section_title(p, "Saving"))
        .child(group(p, "saving", vec![
            choice(
                p,
                "compression",
                "Compression",
                Some("Used when a recording is saved from Quick Access or right after recording. Original keeps the file as recorded."),
                &COMPRESSION,
                s.video_quality,
                |s, v| s.video_quality = v,
            ),
        ]))
        .child(text("Recordings have no sound yet.").font(ui::SMALL).color(p.faint).pl(space::S1))
}

fn history(w: &SettingsWin, p: ui::Pal) -> El {
    let s = &w.s;
    group(
        p,
        "history",
        vec![
            setting(
                p,
                "history-on",
                "Keep a history of captures",
                Some("Off keeps only what's open right now."),
                ui::switch(p, "history-switch", s.history_enabled).label("Keep a history").on_press(|w: &mut SettingsWin, _: &mut Tx| {
                    w.set(|s| s.history_enabled = !s.history_enabled);
                    app::reopen_history();
                }),
            ),
            choice(p, "keep", "Keep items for", None, &KEEP, s.history_keep_days, |s, v| s.history_keep_days = v),
            setting(
                p,
                "history-open",
                "Browse the history",
                None,
                ui::button(p, "history-open-button", "Open History", false).on_press(|_: &mut SettingsWin, _: &mut Tx| {
                    main_do(|m, _| crate::history_win::open(m));
                }),
            ),
        ],
    )
}

fn shortcuts(w: &SettingsWin, p: ui::Pal) -> El {
    let k = Kit::neutral(p.dark);
    let mut rows = Vec::new();
    for (i, action) in Action::ALL.into_iter().enumerate() {
        let recorder = ShortcutRecorder::new(format!("sc-{}", action.id()), &w.recorders[i], move |w: &mut SettingsWin| &mut w.recorders[i])
            .label(action.label())
            .width(200.0)
            .on_change(move |w: &mut SettingsWin, next: Option<&Shortcut>, _: &mut Tx| -> Result<(), ShortcutError> {
                app::rebind(action, next)?;
                w.s = app::settings();
                main_do(|m, _| tray::refresh(m));
                Ok(())
            })
            .error_message(|e: &ShortcutError, chord: Option<&Shortcut>| shortcut_error_message(e, chord))
            .build(&k);
        rows.push(setting(p, &format!("row-{}", action.id()), action.label(), None, recorder));
    }
    col().key("shortcuts").gap(space::S3)
        .child(text("Click a shortcut, then press the new keys. Backspace clears it.").font(ui::SMALL).color(p.muted).pl(space::S1))
        .child(group(p, "shortcut-rows", rows))
        .child(
            row().key("reset-row").justify_end().child(ui::button(p, "reset", "Restore Defaults", false).on_press(|w: &mut SettingsWin, _: &mut Tx| {
                w.set(|s| s.shortcuts.clear());
                main_do(|m, _| {
                    app::register_shortcuts(m);
                    tray::refresh(m);
                });
                let fresh = SettingsWin::load();
                w.recorders = fresh.recorders;
            })),
        )
}

fn about(p: ui::Pal) -> El {
    col().key("about").gap(space::S3)
        .child(
            row().key("about-head").gap(space::S3).center_y()
                .child(el().size(56.0, 56.0).radius(14.0).fill(p.accent).center().child(icon(&icons::CAMERA, 30.0).color(Color::WHITE)))
                .child(
                    col().gap(2.0)
                        .child(text("Snapr").font(ui::LARGE).color(p.text))
                        .child(text(format!("Version {}", env!("CARGO_PKG_VERSION"))).font(ui::BODY).color(p.muted)),
                ),
        )
        .child(text("Screenshots, recordings, annotation and OCR for macOS and Windows, built with the Rune UI framework.").font(ui::BODY).color(p.text))
        .child(text("Open source under the MIT licence. The Inter typeface is under the SIL Open Font License.").font(ui::SMALL).color(p.muted))
}
