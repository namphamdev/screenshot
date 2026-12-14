//! The capture history: a grid of everything captured recently, to open, copy, reveal or
//! delete. Thumbnails load a few at a time so the window opens at once.

use std::sync::Arc;
use std::time::Duration;

use rune::tok::{radius, space};
use rune::{AppSpec, Color, Cx, DragItem, El, Pixels, ScrollSpec, SurfaceFit, Tx, WindowSpec, col, el, icon, row, text};
use snapr_history::{Entry, Kind};

use crate::app::{self, Main, main_do};
use crate::{icons, ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Screenshots,
    Recordings,
}

impl Filter {
    fn keeps(self, kind: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::Screenshots => kind.is_image(),
            Filter::Recordings => !kind.is_image(),
        }
    }
}

pub struct Row {
    pub entry: Entry,
    pub thumb: Option<Pixels>,
    pub path: std::path::PathBuf,
}

#[derive(Default)]
pub struct HistoryWin {
    pub rows: Vec<Row>,
    pub filter: Filter,
    pub hovered: Option<String>,
    pub confirm_clear: bool,
    pub status: Option<String>,
}

impl HistoryWin {
    pub fn load() -> Self {
        let mut w = HistoryWin::default();
        w.reload();
        w
    }

    fn reload(&mut self) {
        let rows = app::with_history(|h| {
            h.entries()
                .iter()
                .rev()
                .map(|e| Row { path: h.item_path(e), entry: e.clone(), thumb: None })
                .collect::<Vec<_>>()
        });
        self.rows = rows.unwrap_or_default();
        self.confirm_clear = false;
    }

    /// Loads up to `n` missing thumbnails. True when any loaded.
    fn load_thumbs(&mut self, n: usize) -> bool {
        let missing: Vec<usize> = self.rows.iter().enumerate().filter(|(_, r)| r.thumb.is_none()).map(|(i, _)| i).take(n).collect();
        if missing.is_empty() {
            return false;
        }
        for i in missing {
            let id = self.rows[i].entry.id.clone();
            let img = app::with_history(|h| h.load_thumb(&id).ok()).flatten();
            self.rows[i].thumb = Some(match img {
                Some(img) => ui::pixels(&img),
                None => Pixels::from_rgba(1, 1, vec![40, 42, 48, 255]),
            });
        }
        true
    }

    fn remove(&mut self, id: &str) {
        match app::with_history(|h| h.remove(id)) {
            Some(Ok(())) => self.rows.retain(|r| r.entry.id != id),
            Some(Err(e)) => self.status = Some(format!("Couldn't delete: {e}")),
            None => {}
        }
    }

    fn clear(&mut self) {
        if !self.confirm_clear {
            self.confirm_clear = true;
            return;
        }
        if let Some(Err(e)) = app::with_history(|h| h.clear()) {
            self.status = Some(format!("Couldn't clear: {e}"));
        }
        self.reload();
    }

    fn open_row(&mut self, id: &str) {
        let Some(row) = self.rows.iter().find(|r| r.entry.id == id) else { return };
        if row.entry.kind.is_image() {
            let id = id.to_owned();
            match app::with_history(|h| h.load_image(&id)) {
                Some(Ok(img)) => app::edit(Arc::new(img), 1.0, Some(id)),
                Some(Err(e)) => self.status = Some(format!("Couldn't open: {e}")),
                None => {}
            }
        } else {
            crate::video_editor::edit(row.path.clone(), Some(id.to_owned()));
        }
    }

    fn copy_row(&mut self, id: &str) {
        let Some(row) = self.rows.iter().find(|r| r.entry.id == id) else { return };
        let result = if row.entry.kind.is_image() {
            match image::open(&row.path) {
                Ok(img) => app::copy_image(&img.to_rgba8()),
                Err(e) => Err(e.to_string()),
            }
        } else {
            app::copy_file(&row.path)
        };
        self.status = Some(match result {
            Ok(()) => "Copied to the clipboard".into(),
            Err(e) => format!("Couldn't copy: {e}"),
        });
    }
}

/// Opens the history window, or brings it forward.
pub fn open(m: &mut Main) {
    if let Some(h) = &m.history_window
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
        min_size: Some((560.0, 420.0)),
        ..AppSpec::without_init("Snapr History", (880.0, 640.0), view)
    };
    let handle = rune::open_window(WindowSpec::new("snapr-history", spec).state(HistoryWin::load()));
    crate::dock::track(handle.clone());
    m.history_window = Some(handle);
}

fn poll(w: &mut HistoryWin, _: f64, tx: &mut Tx) -> bool {
    let changed = w.load_thumbs(6);
    if changed {
        tx.wake_after(Duration::from_millis(16));
    }
    changed
}

fn when(secs: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(secs);
    let ago = now.saturating_sub(secs);
    match ago {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", ago / 60),
        3600..86_400 => format!("{} h ago", ago / 3600),
        _ => format!("{} days ago", ago / 86_400),
    }
}

const CARD_W: f32 = 196.0;
const THUMB_H: f32 = 124.0;

pub fn view(w: &HistoryWin, cx: &mut Cx<HistoryWin>) -> El {
    let p = ui::pal(ui::theme_dark(cx.system_dark()));
    let (ww, wh) = cx.window_size();
    let shown: Vec<&Row> = w.rows.iter().filter(|r| w.filter.keeps(r.entry.kind)).collect();

    let filter = match w.filter {
        Filter::All => 0,
        Filter::Screenshots => 1,
        Filter::Recordings => 2,
    };
    let header = row()
        .key("header")
        .h(56.0)
        .px(20.0)
        .pl(20.0_f32.max(cx.titlebar_inset() + space::S2))
        .gap(space::S3)
        .center_y()
        .fill(p.panel)
        .border(1.0, p.border)
        .child(text("History").font(ui::TITLE).color(p.text))
        .child(text(format!("{} items", shown.len())).font(ui::LABEL).color(p.muted))
        .child(el().grow(1.0))
        .child(ui::segmented(p, "filter", &["All", "Screenshots", "Recordings"], filter, |w: &mut HistoryWin, i, _| {
            w.filter = [Filter::All, Filter::Screenshots, Filter::Recordings][i];
        }))
        .child(ui::icon_button(p, "settings", &icons::GEAR, "Settings", false).on_press(|_: &mut HistoryWin, _: &mut Tx| {
            main_do(|m, _| crate::settings_win::open(m));
        }))
        .child(
            row().key("clear").role("button").label("Clear history").h(30.0).px(space::S3).center().radius(radius::MD)
                .fill(if w.confirm_clear { p.danger } else { p.raised })
                .border(1.0, if w.confirm_clear { Color::TRANSPARENT } else { p.border })
                .hover(if w.confirm_clear { p.danger.mix(Color::WHITE, 0.1) } else { p.hover })
                .child(text(if w.confirm_clear { "Click again to clear" } else { "Clear All" }).font(ui::LABEL)
                    .color(if w.confirm_clear { Color::WHITE } else { p.text }))
                .on_press(|w: &mut HistoryWin, _: &mut Tx| w.clear()),
        );

    let body = if shown.is_empty() {
        col()
            .key("empty")
            .grow(1.0)
            .center()
            .gap(space::S2)
            .child(icon(&icons::CLOCK, 40.0).color(p.faint))
            .child(text("Nothing here yet").font(ui::SECTION).color(p.text))
            .child(text("Your screenshots and recordings show up here.").font(ui::BODY).color(p.muted))
    } else {
        let mut grid = row().key("grid").flex_wrap().gap(16.0).padding(20.0);
        for r in shown {
            grid = grid.child(card(w, r, p));
        }
        col().key("scroll").grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(grid)
    };

    let mut root = col().key("history").w(ww).h(wh).fill(p.bg).child(header).child(body);
    if let Some(msg) = &w.status {
        root = root.child(row().key("status").h(28.0).px(20.0).center_y().fill(p.panel).child(text(msg.clone()).font(ui::SMALL).color(p.muted)));
    }
    root
}

fn card(w: &HistoryWin, r: &Row, p: ui::Pal) -> El {
    let id = r.entry.id.clone();
    let hovered = w.hovered.as_deref() == Some(id.as_str());
    let mut thumb = el().key("thumb").w(CARD_W).h(THUMB_H).radius(radius::MD).clip_rounded(radius::MD).fill(p.raised);
    if let Some(px) = &r.thumb {
        thumb = thumb.child(el().w(CARD_W).h(THUMB_H).pixels_fit(px, SurfaceFit::Fit));
    }
    if !r.entry.kind.is_image() {
        thumb = thumb.child(
            el().key("play").absolute(CARD_W / 2.0 - 18.0, THUMB_H / 2.0 - 18.0).size(36.0, 36.0).radius(18.0).center()
                .fill(Color::srgba(0x00_00_00_99)).child(icon(&icons::PLAY, 16.0).color(Color::WHITE)),
        );
    }
    if hovered {
        let btn = |key: &'static str, glyph: &'static rune::Icon, tip: &str| {
            el().key(key).role("button").label(tip).help(tip).size(28.0, 28.0).center().radius(14.0)
                .fill(Color::srgba(0x1A_1B_20_E6)).hover(Color::srgba(0x3A_3D_46_F2))
                .child(icon(glyph, 14.0).color(Color::WHITE))
        };
        let (a, b, c, d) = (id.clone(), id.clone(), id.clone(), id.clone());
        let mut tools = row().key("tools").absolute(6.0, THUMB_H - 34.0).gap(4.0)
            .child(btn("open", &icons::EDIT, if r.entry.kind.is_image() { "Open" } else { "Edit video" }).on_press(move |w: &mut HistoryWin, _: &mut Tx| w.open_row(&a)))
            .child(btn("copy", &icons::COPY, "Copy").on_press(move |w: &mut HistoryWin, _: &mut Tx| w.copy_row(&b)));
        if !r.entry.kind.is_image() {
            let path = r.path.clone();
            tools = tools.child(btn("player", &icons::OPEN, "Open in player").on_press(move |_: &mut HistoryWin, _: &mut Tx| {
                let _ = rune::open_path(&path);
            }));
        }
        if r.entry.kind.is_image() {
            let path = r.path.clone();
            tools = tools.child(btn("pin", &icons::PIN, "Pin").on_press(move |w: &mut HistoryWin, _: &mut Tx| {
                match image::open(&path) {
                    Ok(img) => {
                        let img = Arc::new(img.to_rgba8());
                        main_do(move |_, _| crate::pin::open(img, 1.0, None));
                    }
                    Err(e) => w.status = Some(format!("Couldn't pin: {e}")),
                }
            }));
        }
        let reveal = r.entry.saved_to.clone().filter(|p| p.exists()).unwrap_or_else(|| r.path.clone());
        tools = tools
            .child(btn("reveal", &icons::FOLDER, "Show in folder").on_press(move |_: &mut HistoryWin, _: &mut Tx| {
                let _ = rune::reveal_path(&reveal);
            }))
            .child(btn("delete", &icons::TRASH, "Delete").on_press(move |w: &mut HistoryWin, _: &mut Tx| w.remove(&c)));
        thumb = thumb.child(tools);
        let _ = d;
    }

    let path = r.path.clone();
    let hover_id = id.clone();
    let open_id = id.clone();
    col()
        .key(format!("item-{id}"))
        .w(CARD_W)
        .gap(6.0)
        .child(thumb)
        .child(
            row().key("meta").justify_between().center_y()
                .child(text(r.entry.kind.label()).font(ui::LABEL).color(p.text))
                .child(text(when(r.entry.created)).font(ui::SMALL).color(p.muted)),
        )
        .child(text(format!("{} × {}", r.entry.width, r.entry.height)).font(ui::SMALL).color(p.faint))
        .on_hover_change(move |w: &mut HistoryWin, inside: bool, _: &mut Tx| {
            if inside {
                w.hovered = Some(hover_id.clone());
            } else if w.hovered.as_deref() == Some(hover_id.as_str()) {
                w.hovered = None;
            }
        })
        .on_double_press(move |w: &mut HistoryWin, _: &mut Tx| w.open_row(&open_id))
        .drag_out(move |_: &HistoryWin| Some(DragItem::new().file(path.clone())))
}
