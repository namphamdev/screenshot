//! Colours, type and small building blocks shared by every window and overlay.

use rune::tok::{radius, space, type_};
use rune::{Color, El, Icon, TextStyle, Tx, el, icon, row, text};

/// The palette. Overlays (picker, Quick Access, HUDs) always use the dark one so they read on
/// any wallpaper; windows follow the theme setting.
#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color,
    pub panel: Color,
    pub raised: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub danger: Color,
    pub hover: Color,
    pub press: Color,
    pub shadow: Color,
}

pub fn pal(dark: bool) -> Pal {
    if dark {
        Pal {
            dark,
            bg: Color::srgb(0x16_17_1B),
            panel: Color::srgb(0x1E_20_25),
            raised: Color::srgb(0x2A_2D_34),
            border: Color::srgba(0xFF_FF_FF_1A),
            text: Color::srgb(0xF2_F3_F5),
            muted: Color::srgb(0xA0_A4_AE),
            faint: Color::srgb(0x6B_70_7B),
            accent: Color::srgb(0x4F_8C_FF),
            accent_text: Color::WHITE,
            danger: Color::srgb(0xFF_45_3A),
            hover: Color::srgba(0xFF_FF_FF_14),
            press: Color::srgba(0xFF_FF_FF_22),
            shadow: Color::srgba(0x00_00_00_66),
        }
    } else {
        Pal {
            dark,
            bg: Color::srgb(0xF5_F6_F8),
            panel: Color::WHITE,
            raised: Color::srgb(0xEC_EE_F2),
            border: Color::srgba(0x00_00_00_17),
            text: Color::srgb(0x16_18_1D),
            muted: Color::srgb(0x5F_64_6E),
            faint: Color::srgb(0x9A_9F_A8),
            accent: Color::srgb(0x2F_6F_F0),
            accent_text: Color::WHITE,
            danger: Color::srgb(0xE5_34_2A),
            hover: Color::srgba(0x00_00_00_0D),
            press: Color::srgba(0x00_00_00_17),
            shadow: Color::srgba(0x00_00_00_29),
        }
    }
}

/// Glass used by the floating overlays.
pub fn hud() -> Pal { pal(true) }

pub const BODY: TextStyle = type_::BODY;
pub const LABEL: TextStyle = type_::LABEL;
pub const SECTION: TextStyle = type_::SECTION;
pub const TITLE: TextStyle = type_::TITLE;
pub const SMALL: TextStyle = TextStyle::new(11.0, 500.0);
pub const LARGE: TextStyle = TextStyle::new(20.0, 600.0);
pub const HUGE: TextStyle = TextStyle::new(96.0, 700.0);
pub const MONO: TextStyle = TextStyle::new(13.0, 600.0);

/// A square icon button for toolbars.
pub fn icon_button(p: Pal, key: impl Into<String>, glyph: &'static Icon, tip: &str, active: bool) -> El {
    let fg = if active { p.accent_text } else { p.text };
    el().key(key.into())
        .role("button")
        .label(tip).help(tip)
        .size(32.0, 32.0)
        .center()
        .radius(radius::MD)
        .fill(if active { p.accent } else { Color::TRANSPARENT })
        .hover(if active { p.accent } else { p.hover })
        .press(p.press)
        .child(icon(glyph, 18.0).color(fg))
}

/// A labelled button. `primary` fills it with the accent colour.
pub fn button(p: Pal, key: impl Into<String>, label: &str, primary: bool) -> El {
    row().key(key.into())
        .role("button")
        .label(label)
        .h(30.0)
        .px(space::S3)
        .gap(space::S1)
        .center()
        .radius(radius::MD)
        .fill(if primary { p.accent } else { p.raised })
        .border(1.0, if primary { Color::TRANSPARENT } else { p.border })
        .hover(if primary { p.accent.mix(Color::WHITE, 0.12) } else { p.hover })
        .press(p.press)
        .child(text(label).font(LABEL).color(if primary { p.accent_text } else { p.text }))
}

/// A button with an icon in front of its label.
pub fn icon_label_button(p: Pal, key: impl Into<String>, glyph: &'static Icon, label: &str) -> El {
    row().key(key.into())
        .role("button")
        .label(label)
        .h(30.0)
        .px(space::S2)
        .gap(6.0)
        .center()
        .radius(radius::MD)
        .fill(p.raised)
        .hover(p.hover)
        .press(p.press)
        .child(icon(glyph, 15.0).color(p.text))
        .child(text(label).font(LABEL).color(p.text))
}

/// An on/off switch.
pub fn switch(p: Pal, key: impl Into<String>, on: bool) -> El {
    let (w, h, k) = (36.0, 20.0, 16.0);
    let inset = (h - k) / 2.0;
    el().key(key.into())
        .role("switch")
        .checked(on)
        .size(w, h)
        .radius(h / 2.0)
        .fill(if on { p.accent } else { p.raised })
        .border(1.0, if on { Color::TRANSPARENT } else { p.border })
        .child(
            el().key("knob")
                .size(k, k)
                .absolute(if on { w - k - inset } else { inset }, inset)
                .radius(k / 2.0)
                .fill(Color::WHITE)
                .shadow(1.0, 2.0, Color::srgba(0x00_00_00_40)),
        )
}

/// A row of mutually exclusive choices. `on_pick` gets the index.
pub fn segmented<S: 'static>(
    p: Pal,
    key: &str,
    labels: &[&str],
    selected: usize,
    on_pick: impl Fn(&mut S, usize, &mut Tx) + Clone + 'static,
) -> El {
    let mut r = row().key(key.to_owned()).h(28.0).padding(2.0).gap(2.0).radius(radius::MD).fill(p.raised);
    for (i, label) in labels.iter().enumerate() {
        let on = i == selected;
        let f = on_pick.clone();
        r = r.child(
            el().key(format!("{key}-{i}"))
                .role("radio")
                .checked(on)
                .label(*label)
                .h(24.0)
                .px(space::S2)
                .center()
                .radius(radius::SM)
                .fill(if on { p.panel } else { Color::TRANSPARENT })
                .shadow(if on { 1.0 } else { 0.0 }, if on { 2.0 } else { 0.0 }, p.shadow)
                .hover(if on { p.panel } else { p.hover })
                .on_press(move |s: &mut S, tx: &mut Tx| f(s, i, tx))
                .child(text(*label).font(LABEL).color(if on { p.text } else { p.muted })),
        );
    }
    r
}

/// A small round colour swatch.
pub fn swatch(key: impl Into<String>, color: Color, selected: bool, ring: Color) -> El {
    el().key(key.into())
        .role("radio")
        .checked(selected)
        .size(22.0, 22.0)
        .center()
        .radius(11.0)
        .border(2.0, if selected { ring } else { Color::TRANSPARENT })
        .child(el().size(16.0, 16.0).radius(8.0).fill(color).border(1.0, Color::srgba(0x00_00_00_30)))
}

/// A thin divider for toolbars.
pub fn vsep(p: Pal) -> El { el().w(1.0).h(20.0).mx(4.0).fill(p.border) }

pub fn rgba_color(c: snapr_annotate::Rgba) -> Color {
    Color::srgb_u8(c.r, c.g, c.b).alpha(c.a as f32 / 255.0)
}

/// Keycaps such as "⌥⇧4" or "Alt+Shift+4" for an accelerator string.
pub fn keycaps(accel: &str) -> String {
    match accel.parse::<rune::Shortcut>() {
        Ok(s) => s.keycaps().join(if cfg!(target_os = "macos") { "" } else { "+" }),
        Err(_) => accel.to_owned(),
    }
}

/// Formats seconds as m:ss.
pub fn clock(secs: u64) -> String { format!("{}:{:02}", secs / 60, secs % 60) }

/// The `Pixels` for an image.
pub fn pixels(img: &image::RgbaImage) -> rune::Pixels {
    rune::Pixels::from_rgba(img.width(), img.height(), img.as_raw().clone())
}

/// Whether windows should be dark, from the theme setting and the system appearance.
pub fn theme_dark(system_dark: bool) -> bool {
    match crate::app::settings().theme {
        snapr_core::settings::Theme::System => system_dark,
        snapr_core::settings::Theme::Light => false,
        snapr_core::settings::Theme::Dark => true,
    }
}
