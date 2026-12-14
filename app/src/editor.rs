//! The annotation editor: one window per capture with arrows, shapes, text, counters, blur,
//! pixelate, spotlight, crop and the background tool. The image is rendered on the CPU by
//! `snapr-annotate` after every change, so what you see is exactly what gets copied or saved.

use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use rune::tok::{radius, space};
use rune::{
    AppSpec, Color, Cursor, Cx, Drag, DragItem, El, FileDialogOptions, Key, KeyEvent, Phase, Pixels, SurfaceFit,
    TextEdit, Tx, WindowSpec, col, el, icon, row, text, text_input,
};
use snapr_annotate::{
    ArrowStyle, Background, BackgroundFill, Document, GRADIENTS, History, ItemId, PALETTE, Shape, Style, TextBox,
};
use snapr_core::{Point, Rect};
use snapr_history::Kind;

use crate::app::{self, main_do};
use crate::{icons, pin, ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Arrow,
    Line,
    Rect,
    Ellipse,
    Pen,
    Highlighter,
    Text,
    Counter,
    Blur,
    Pixelate,
    Spotlight,
    Crop,
}

impl Tool {
    pub const ALL: [Tool; 13] = [
        Tool::Select,
        Tool::Arrow,
        Tool::Line,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Pen,
        Tool::Highlighter,
        Tool::Text,
        Tool::Counter,
        Tool::Blur,
        Tool::Pixelate,
        Tool::Spotlight,
        Tool::Crop,
    ];

    fn icon(self) -> &'static rune::Icon {
        match self {
            Tool::Select => &icons::SELECT,
            Tool::Arrow => &icons::ARROW,
            Tool::Line => &icons::LINE,
            Tool::Rect => &icons::RECT,
            Tool::Ellipse => &icons::ELLIPSE,
            Tool::Pen => &icons::PEN,
            Tool::Highlighter => &icons::HIGHLIGHTER,
            Tool::Text => &icons::TEXT,
            Tool::Counter => &icons::COUNTER,
            Tool::Blur => &icons::BLUR,
            Tool::Pixelate => &icons::PIXELATE,
            Tool::Spotlight => &icons::SPOTLIGHT,
            Tool::Crop => &icons::CROP,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tool::Select => "Select and move (V)",
            Tool::Arrow => "Arrow (A)",
            Tool::Line => "Line (L)",
            Tool::Rect => "Rectangle (R)",
            Tool::Ellipse => "Ellipse (O)",
            Tool::Pen => "Pen (P)",
            Tool::Highlighter => "Highlighter (H)",
            Tool::Text => "Text (T)",
            Tool::Counter => "Counter (N)",
            Tool::Blur => "Blur (B)",
            Tool::Pixelate => "Pixelate (X)",
            Tool::Spotlight => "Spotlight (S)",
            Tool::Crop => "Crop (C)",
        }
    }

    fn hotkey(c: &str) -> Option<Tool> {
        Some(match c {
            "v" => Tool::Select,
            "a" => Tool::Arrow,
            "l" => Tool::Line,
            "r" => Tool::Rect,
            "o" => Tool::Ellipse,
            "p" => Tool::Pen,
            "h" => Tool::Highlighter,
            "t" => Tool::Text,
            "n" => Tool::Counter,
            "b" => Tool::Blur,
            "x" => Tool::Pixelate,
            "s" => Tool::Spotlight,
            "c" => Tool::Crop,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
enum Gesture {
    Create { id: ItemId, start: Point },
    Move { id: ItemId, last: Point },
    Crop { start: Point },
}

pub struct Editor {
    pub doc: Document,
    undo: History,
    pub tool: Tool,
    pub style: Style,
    filled: bool,
    arrow: ArrowStyle,
    text_box: TextBox,
    text_size: f32,
    pub selected: Option<ItemId>,
    gesture: Option<Gesture>,
    px: Pixels,
    /// Size of the rendered image in pixels.
    out: (u32, u32),
    /// Where the rendered image's (0, 0) sits in base pixels.
    origin: Point,
    edit: TextEdit,
    pub panel: bool,
    entry: Option<String>,
    saved: Option<PathBuf>,
    status: Option<String>,
}

impl Editor {
    pub fn new(image: Arc<RgbaImage>, scale: f32, entry: Option<String>) -> Self {
        let doc = Document::new(image, scale);
        let mut e = Editor {
            doc,
            undo: History::default(),
            tool: Tool::Arrow,
            style: Style::default(),
            filled: false,
            arrow: ArrowStyle::Standard,
            text_box: TextBox::Plain,
            text_size: 24.0,
            selected: None,
            gesture: None,
            px: Pixels::from_rgba(1, 1, vec![0; 4]),
            out: (1, 1),
            origin: Point::new(0.0, 0.0),
            edit: TextEdit::new(""),
            panel: false,
            entry,
            saved: None,
            status: None,
        };
        e.refresh();
        e
    }

    /// Re-renders the canvas.
    pub fn refresh(&mut self) {
        let cropping = self.tool == Tool::Crop;
        let img = if cropping { snapr_annotate::render_uncropped(&self.doc) } else { snapr_annotate::render(&self.doc) };
        self.origin = if cropping { Point::new(0.0, 0.0) } else { self.doc.render_origin() };
        self.out = (img.width().max(1), img.height().max(1));
        self.px = ui::pixels(&img);
    }

    fn output(&self) -> RgbaImage { snapr_annotate::render(&self.doc) }

    fn record(&mut self) { self.undo.record(&self.doc); }

    fn set_tool(&mut self, tool: Tool) {
        let was_crop = self.tool == Tool::Crop;
        self.tool = tool;
        if tool != Tool::Select && tool != Tool::Text {
            self.selected = None;
        }
        if was_crop != (tool == Tool::Crop) {
            self.refresh();
        }
    }

    /// Element-local point to base-image pixels.
    fn to_doc(&self, x: f32, y: f32, w: f32, h: f32) -> Point {
        let kx = self.out.0 as f64 / w.max(1.0) as f64;
        let ky = self.out.1 as f64 / h.max(1.0) as f64;
        Point::new(self.origin.x + x as f64 * kx, self.origin.y + y as f64 * ky)
    }

    /// Base-image rect to element-local points, for an element `w` points wide.
    fn to_view(&self, r: Rect, w: f32) -> Rect {
        let k = w as f64 / self.out.0 as f64;
        Rect::new((r.x - self.origin.x) * k, (r.y - self.origin.y) * k, r.w * k, r.h * k)
    }

    fn select(&mut self, id: Option<ItemId>) {
        self.selected = id;
        if let Some(Shape::Text { text, .. }) = id.and_then(|id| self.doc.get(id)).map(|i| &i.shape) {
            self.edit = TextEdit::new(text.clone());
            let len = self.edit.text.len();
            self.edit.set_selection(0, len);
        }
    }

    fn selected_text(&self) -> Option<&str> {
        match self.selected.and_then(|id| self.doc.get(id)).map(|i| &i.shape) {
            Some(Shape::Text { text, .. }) => Some(text),
            _ => None,
        }
    }

    /// Applies a style change to the selection too.
    fn restyle(&mut self, f: impl Fn(&mut Style)) {
        f(&mut self.style);
        if let Some(id) = self.selected {
            self.record();
            if let Some(item) = self.doc.get_mut(id) {
                f(&mut item.style);
            }
            self.refresh();
        }
    }

    fn delete_selected(&mut self) {
        if let Some(id) = self.selected.take() {
            self.record();
            self.doc.remove(id);
            self.refresh();
        }
    }

    fn undo(&mut self) {
        if self.undo.undo(&mut self.doc) {
            self.selected = None;
            self.refresh();
        }
    }

    fn redo(&mut self) {
        if self.undo.redo(&mut self.doc) {
            self.selected = None;
            self.refresh();
        }
    }

    fn set_status(&mut self, msg: impl Into<String>) { self.status = Some(msg.into()); }

    // -----------------------------------------------------------------------------------------
    // Canvas gestures

    pub fn drag(&mut self, d: &Drag) {
        let p = self.to_doc(d.x, d.y, d.w, d.h);
        match d.phase {
            Phase::Down => self.press(self.to_doc(d.start_x, d.start_y, d.w, d.h)),
            Phase::Move => self.drag_to(p),
            Phase::Up => {
                if d.cancelled() {
                    self.undo();
                    self.gesture = None;
                    return;
                }
                self.drag_to(p);
                self.release();
            }
        }
    }

    fn press(&mut self, p: Point) {
        let tol = 6.0 * self.doc.scale as f64;
        self.status = None;
        match self.tool {
            Tool::Select => {
                let hit = self.doc.hit(p, tol);
                self.select(hit);
                if let Some(id) = hit {
                    self.record();
                    self.gesture = Some(Gesture::Move { id, last: p });
                }
                self.refresh();
            }
            Tool::Text => {
                if let Some(id) = self.doc.hit(p, tol).filter(|id| matches!(self.doc.get(*id).map(|i| &i.shape), Some(Shape::Text { .. }))) {
                    self.select(Some(id));
                    self.record();
                    self.gesture = Some(Gesture::Move { id, last: p });
                    return;
                }
                self.record();
                let id = self.doc.add(
                    Shape::Text { at: p, text: "Text".into(), size: self.text_size, boxed: self.text_box },
                    self.style,
                );
                self.select(Some(id));
                self.refresh();
            }
            Tool::Counter => {
                self.record();
                let n = self.doc.next_counter();
                self.doc.add(Shape::Counter { at: p, n }, self.style);
                self.refresh();
            }
            Tool::Crop => self.gesture = Some(Gesture::Crop { start: p }),
            tool => {
                self.record();
                let shape = match tool {
                    Tool::Arrow => Shape::Arrow { from: p, to: p, style: self.arrow },
                    Tool::Line => Shape::Line { from: p, to: p },
                    Tool::Rect => Shape::Rect { rect: Rect::new(p.x, p.y, 0.0, 0.0), filled: self.filled },
                    Tool::Ellipse => Shape::Ellipse { rect: Rect::new(p.x, p.y, 0.0, 0.0), filled: self.filled },
                    Tool::Pen => Shape::Pen { points: vec![p] },
                    Tool::Highlighter => Shape::Highlighter { points: vec![p] },
                    Tool::Blur => Shape::Blur { rect: Rect::new(p.x, p.y, 0.0, 0.0) },
                    Tool::Pixelate => Shape::Pixelate { rect: Rect::new(p.x, p.y, 0.0, 0.0) },
                    _ => Shape::Spotlight { rect: Rect::new(p.x, p.y, 0.0, 0.0) },
                };
                let mut style = self.style;
                if tool == Tool::Highlighter {
                    style.width = style.width.max(4.0) * 3.0;
                }
                let id = self.doc.add(shape, style);
                self.selected = None;
                self.gesture = Some(Gesture::Create { id, start: p });
            }
        }
    }

    fn drag_to(&mut self, p: Point) {
        match self.gesture.clone() {
            Some(Gesture::Create { id, start }) => {
                if let Some(item) = self.doc.get_mut(id) {
                    match &mut item.shape {
                        Shape::Arrow { to, .. } | Shape::Line { to, .. } => *to = p,
                        Shape::Rect { rect, .. }
                        | Shape::Ellipse { rect, .. }
                        | Shape::Blur { rect }
                        | Shape::Pixelate { rect }
                        | Shape::Spotlight { rect } => *rect = Rect::from_corners(start, p),
                        Shape::Pen { points } | Shape::Highlighter { points } => {
                            if points.last().is_none_or(|l| (l.x - p.x).abs() + (l.y - p.y).abs() > 1.0) {
                                points.push(p);
                            }
                        }
                        _ => {}
                    }
                }
                self.refresh();
            }
            Some(Gesture::Move { id, last }) => {
                if let Some(item) = self.doc.get_mut(id) {
                    item.translate(p.x - last.x, p.y - last.y);
                }
                self.gesture = Some(Gesture::Move { id, last: p });
                self.refresh();
            }
            Some(Gesture::Crop { start }) => {
                let full = Rect::new(0.0, 0.0, self.doc.width() as f64, self.doc.height() as f64);
                let r = Rect::from_corners(start, p).intersect(&full);
                self.doc.crop = r.filter(|r| r.w >= 4.0 && r.h >= 4.0);
            }
            None => {}
        }
    }

    fn release(&mut self) {
        match self.gesture.take() {
            Some(Gesture::Create { id, .. }) => {
                if self.doc.get(id).is_some_and(|i| i.is_degenerate()) {
                    self.doc.remove(id);
                }
                self.refresh();
            }
            Some(Gesture::Crop { .. }) => {
                self.record();
            }
            _ => {}
        }
    }

    // -----------------------------------------------------------------------------------------
    // Output

    fn copy(&mut self) {
        let img = self.output();
        match app::copy_image(&img) {
            Ok(()) => self.set_status("Copied to the clipboard"),
            Err(e) => self.set_status(format!("Couldn't copy: {e}")),
        }
    }

    fn save(&mut self) {
        let img = self.output();
        let s = app::settings();
        let result = match &self.saved {
            Some(path) => app::write_image(&img, path, &s).map(|_| path.clone()),
            None => app::save_image(&img, &s, Kind::Screenshot),
        };
        match result {
            Ok(path) => {
                self.remember(&img, &path);
                self.set_status(format!("Saved {}", path.file_name().unwrap_or_default().to_string_lossy()));
                self.saved = Some(path);
            }
            Err(e) => self.set_status(format!("Couldn't save: {e}")),
        }
    }

    fn remember(&self, img: &RgbaImage, path: &std::path::Path) {
        if let Some(id) = &self.entry {
            let id = id.clone();
            let path = path.to_path_buf();
            let img = img.clone();
            std::thread::spawn(move || {
                app::with_history(|h| {
                    let _ = h.update_image(&id, &img);
                    let _ = h.mark_saved(&id, &path);
                });
            });
        }
    }

    fn save_as(&mut self, tx: &mut Tx) {
        let s = app::settings();
        let stem = snapr_core::naming::file_stem(&s.file_name_template, snapr_core::naming::now(), 1, "Screenshot");
        let options = FileDialogOptions {
            title: "Save Screenshot".into(),
            directory: Some(s.save_dir.clone()),
            file_name: Some(format!("{stem}.{}", s.format.extension())),
            filters: vec![
                ("PNG image".into(), vec!["png".into()]),
                ("JPEG image".into(), vec!["jpg".into(), "jpeg".into()]),
                ("WebP image".into(), vec!["webp".into()]),
            ],
            ..Default::default()
        };
        tx.save_file(options, |e: &mut Editor, result, _: &mut Tx| match result {
            Ok(Some(mut path)) => {
                if path.extension().is_none() {
                    path.set_extension("png");
                }
                let img = e.output();
                match app::write_image(&img, &path, &app::settings()) {
                    Ok(()) => {
                        e.remember(&img, &path);
                        e.set_status(format!("Saved {}", path.display()));
                        e.saved = Some(path);
                    }
                    Err(err) => e.set_status(format!("Couldn't save: {err}")),
                }
            }
            Ok(None) => {}
            Err(err) => e.set_status(format!("Couldn't open the save dialog: {err:?}")),
        });
    }

    fn pin(&mut self) {
        let img = Arc::new(self.output());
        let scale = self.doc.scale;
        main_do(move |_, _| pin::open(img, scale, None));
    }

    /// Writes the current image to a temporary file for dragging into other apps.
    fn drag_file(&self) -> Option<PathBuf> {
        let dir = std::env::temp_dir().join("snapr-drag");
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join(format!("Snapr {}.png", snapr_core::naming::file_stem("{date} at {time}", snapr_core::naming::now(), 1, "")));
        let mut s = app::settings();
        s.format = snapr_core::settings::ImageFormat::Png;
        app::write_image(&self.output(), &path, &s).ok()?;
        Some(path)
    }

    fn toggle_background(&mut self) {
        self.record();
        self.panel = !self.panel;
        if self.panel && self.doc.background.is_none() {
            self.doc.background = Some(Background::default());
        } else if !self.panel {
            self.doc.background = None;
        }
        self.refresh();
    }

    fn set_background(&mut self, f: impl FnOnce(&mut Background)) {
        self.record();
        let bg = self.doc.background.get_or_insert_with(Background::default);
        f(bg);
        self.refresh();
    }
}

/// Opens an editor window. Runs on the UI thread.
pub fn open(image: Arc<RgbaImage>, scale: f32, entry: Option<String>, n: u32) {
    let ed = Editor::new(image, scale, entry);
    let pts = (ed.out.0 as f32 / ed.doc.scale, ed.out.1 as f32 / ed.doc.scale);
    let size = ((pts.0 + 120.0).clamp(820.0, 1440.0), (pts.1 + 220.0).clamp(560.0, 940.0));
    let spec = AppSpec {
        fonts: crate::FONTS,
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((760.0, 520.0)),
        ..AppSpec::without_init("Snapr Editor", size, view)
    };
    let handle = rune::open_window(WindowSpec::new(format!("snapr-editor-{n}"), spec).state(ed));
    // Snapr is an accessory app and Quick Access is a non-activating panel, so a new window
    // would open behind the app in front. Rune leaves a new window's first show to the
    // platform, so focus it (which activates the app) once it is on screen.
    crate::dock::track(handle.clone());
    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if handle.is_closed() { return; }
            if handle.is_ready() {
                handle.focus();
                return;
            }
        }
        handle.focus();
    });
}

/// Keeps the selected text item in step with the text field.
pub fn poll(e: &mut Editor, _: f64, _: &mut Tx) -> bool { sync_text(e) }

fn sync_text(e: &mut Editor) -> bool {
    let Some(id) = e.selected else { return false };
    let new = e.edit.text.clone();
    let Some(item) = e.doc.get_mut(id) else { return false };
    if let Shape::Text { text, .. } = &mut item.shape {
        if *text != new {
            *text = new;
            e.refresh();
            return true;
        }
    }
    false
}

pub fn on_key(e: &mut Editor, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Command('z') if ev.mods.shift => e.redo(),
        Key::Command('z') => e.undo(),
        Key::Command('y') => e.redo(),
        Key::Command('c') => e.copy(),
        Key::Command('s') if ev.mods.shift => e.save_as(tx),
        Key::Command('s') => e.save(),
        Key::Backspace | Key::Delete => e.delete_selected(),
        Key::Escape => {
            if e.selected.is_some() {
                e.selected = None;
            } else if e.tool == Tool::Crop {
                e.set_tool(Tool::Select);
            } else {
                return false;
            }
        }
        Key::Enter if e.tool == Tool::Crop => e.set_tool(Tool::Select),
        Key::Text(t) if !ev.mods.cmd => match Tool::hotkey(&t.to_ascii_lowercase()) {
            Some(tool) => e.set_tool(tool),
            None => return false,
        },
        _ => return false,
    }
    true
}

// ---------------------------------------------------------------------------------------------
// View

const TOP: f32 = 52.0;
const PROPS: f32 = 46.0;
const STATUS: f32 = 30.0;
/// The bottom bar's height when it also holds the actions (Copy, Save…).
const STATUS_ACTIONS: f32 = 48.0;
/// The width the tools and the actions need in one toolbar row, not counting the room left for
/// the traffic lights; narrower windows move the actions to the bottom bar so nothing is cut off.
const TOOLBAR_FULL: f32 = 990.0;
const SIDE: f32 = 236.0;

pub fn view(e: &Editor, cx: &mut Cx<Editor>) -> El {
    let p = ui::pal(ui::theme_dark(cx.system_dark()));
    let (w, h) = cx.window_size();
    let inset = cx.titlebar_inset();
    let wide = w >= TOOLBAR_FULL + inset;
    let status_h = if wide { STATUS } else { STATUS_ACTIONS };
    let side = if e.panel { SIDE } else { 0.0 };
    let avail = ((w - side - 64.0).max(80.0), (h - TOP - PROPS - status_h - 56.0).max(80.0));
    let pts = (e.out.0 as f32 / e.doc.scale, e.out.1 as f32 / e.doc.scale);
    let fit = (avail.0 / pts.0).min(avail.1 / pts.1).min(1.0);
    let (dw, dh) = ((pts.0 * fit).max(1.0), (pts.1 * fit).max(1.0));

    let mut middle = row().key("middle").grow(1.0).min_h(0.0).child(canvas(e, p, dw, dh));
    if e.panel {
        middle = middle.child(background_panel(e, p));
    }

    col()
        .key("editor")
        .w(w)
        .h(h)
        .fill(p.bg)
        .child(toolbar(e, p, inset, wide))
        .child(props(e, p))
        .child(middle)
        .child(status_bar(e, p, fit, !wide))
}

/// `inset` keeps the tools clear of the macOS traffic lights drawn over the content.
/// `with_actions` puts Copy, Save and the rest at the trailing end; narrow windows leave them to
/// the bottom bar.
fn toolbar(e: &Editor, p: ui::Pal, inset: f32, with_actions: bool) -> El {
    let mut tools = row().key("tools").gap(2.0).center_y();
    for tool in Tool::ALL {
        tools = tools.child(
            ui::icon_button(p, format!("tool-{tool:?}"), tool.icon(), tool.label(), e.tool == tool)
                .on_press(move |e: &mut Editor, _: &mut Tx| e.set_tool(tool)),
        );
        if matches!(tool, Tool::Select | Tool::Highlighter | Tool::Counter | Tool::Spotlight) {
            tools = tools.child(ui::vsep(p));
        }
    }
    let history = row().key("undo-redo").gap(2.0).center_y()
        .child(ui::icon_button(p, "undo", &icons::UNDO, "Undo", false).opacity(if e.undo.can_undo() { 1.0 } else { 0.4 }).on_press(|e: &mut Editor, _: &mut Tx| e.undo()))
        .child(ui::icon_button(p, "redo", &icons::REDO, "Redo", false).opacity(if e.undo.can_redo() { 1.0 } else { 0.4 }).on_press(|e: &mut Editor, _: &mut Tx| e.redo()));

    let bar = row()
        .key("toolbar")
        .h(TOP)
        .px(space::S3)
        .pl(space::S3.max(inset + space::S2))
        .gap(space::S2)
        .center_y()
        .justify_between()
        .fill(p.panel)
        .border(1.0, p.border)
        .child(row().key("left").gap(space::S2).center_y().child(tools).child(ui::vsep(p)).child(history));
    if with_actions { bar.child(actions(e, p)) } else { bar }
}

/// Background, drag, pin, Copy, Save As and Save.
fn actions(e: &Editor, p: ui::Pal) -> El {
    row().key("actions").gap(space::S2).center_y()
        .child(ui::icon_button(p, "background", &icons::BACKGROUND, "Background", e.panel).on_press(|e: &mut Editor, _: &mut Tx| e.toggle_background()))
        .child(
            ui::icon_button(p, "drag", &icons::DRAG, "Drag into another app", false)
                .cursor(Cursor::Grab)
                .drag_out(|e: &Editor| e.drag_file().map(|f| DragItem::new().file(f))),
        )
        .child(ui::icon_button(p, "pin", &icons::PIN, "Pin to screen", false).on_press(|e: &mut Editor, _: &mut Tx| e.pin()))
        .child(ui::vsep(p))
        .child(ui::icon_label_button(p, "copy", &icons::COPY, "Copy").on_press(|e: &mut Editor, _: &mut Tx| e.copy()))
        .child(ui::icon_label_button(p, "save-as", &icons::FOLDER, "Save As…").on_press(|e: &mut Editor, tx: &mut Tx| e.save_as(tx)))
        .child(ui::button(p, "save", "Save", true).on_press(|e: &mut Editor, _: &mut Tx| e.save()))
}

fn props(e: &Editor, p: ui::Pal) -> El {
    let mut bar = row().key("props").h(PROPS).px(16.0).gap(space::S3).center_y().fill(p.panel);

    let tool = e.tool;
    let styled = !matches!(tool, Tool::Crop | Tool::Blur | Tool::Pixelate | Tool::Spotlight);
    if styled {
        let mut colors = row().key("colors").gap(4.0).center_y();
        for (i, c) in PALETTE.iter().enumerate() {
            let c = *c;
            colors = colors.child(
                ui::swatch(format!("color-{i}"), ui::rgba_color(c), e.style.color == c, p.accent)
                    .label(format!("Colour {}", i + 1))
                    .on_press(move |e: &mut Editor, _: &mut Tx| e.restyle(|s| s.color = c)),
            );
        }
        bar = bar.child(colors).child(ui::vsep(p));
    }

    let widths = [2.0, 4.0, 7.0, 11.0];
    if matches!(tool, Tool::Arrow | Tool::Line | Tool::Rect | Tool::Ellipse | Tool::Pen | Tool::Highlighter | Tool::Counter | Tool::Select) {
        let sel = widths.iter().position(|w| (*w - e.style.width).abs() < 0.5).unwrap_or(1);
        bar = bar.child(text("Width").font(ui::LABEL).color(p.muted)).child(ui::segmented(
            p,
            "width",
            &["S", "M", "L", "XL"],
            sel,
            move |e: &mut Editor, i, _| e.restyle(|s| s.width = widths[i]),
        ));
    }

    match tool {
        Tool::Arrow => {
            let styles = [ArrowStyle::Standard, ArrowStyle::Tapered, ArrowStyle::Double];
            let sel = styles.iter().position(|s| *s == e.arrow).unwrap_or(0);
            bar = bar.child(ui::segmented(p, "arrow-style", &["Standard", "Tapered", "Double"], sel, move |e: &mut Editor, i, _| {
                e.arrow = styles[i];
            }));
        }
        Tool::Rect | Tool::Ellipse => {
            bar = bar.child(ui::segmented(p, "fill", &["Outline", "Filled"], e.filled as usize, |e: &mut Editor, i, _| e.filled = i == 1));
        }
        Tool::Text | Tool::Select if e.selected_text().is_some() || tool == Tool::Text => {
            let sizes = [16.0, 24.0, 36.0, 56.0];
            let sel = sizes.iter().position(|s| (*s - e.text_size).abs() < 0.5).unwrap_or(1);
            bar = bar
                .child(ui::segmented(p, "text-size", &["S", "M", "L", "XL"], sel, move |e: &mut Editor, i, _| {
                    e.text_size = sizes[i];
                    apply_text(e, |size, _| *size = sizes[i]);
                }))
                .child(ui::segmented(p, "text-box", &["Plain", "Outline", "Filled"], e.text_box as usize, |e: &mut Editor, i, _| {
                    let b = [TextBox::Plain, TextBox::Outline, TextBox::Filled][i];
                    e.text_box = b;
                    apply_text(e, |_, boxed| *boxed = b);
                }));
            if let Some(id) = e.selected.filter(|_| e.selected_text().is_some()) {
                bar = bar.child(
                    text_input(&e.edit, ui::BODY)
                        .key(format!("text-field-{id}"))
                        .label("Text")
                        .w(240.0)
                        .py(5.0)
                        .px(space::S2)
                        .radius(radius::MD)
                        .fill(p.raised)
                        .border(1.0, p.border)
                        .color(p.text)
                        .autofocus()
                        .on_edit(|e: &mut Editor| &mut e.edit),
                );
            }
        }
        Tool::Crop => {
            bar = bar
                .child(text("Drag over the image to crop. Enter to finish.").font(ui::LABEL).color(p.muted))
                .child(ui::button(p, "crop-reset", "Reset", false).on_press(|e: &mut Editor, _: &mut Tx| {
                    e.record();
                    e.doc.crop = None;
                    e.refresh();
                }))
                .child(ui::button(p, "crop-done", "Done", true).on_press(|e: &mut Editor, _: &mut Tx| e.set_tool(Tool::Select)));
        }
        Tool::Blur | Tool::Pixelate | Tool::Spotlight => {
            let hint = match tool {
                Tool::Blur => "Drag over anything private to blur it.",
                Tool::Pixelate => "Drag over anything private to pixelate it.",
                _ => "Drag to highlight an area; the rest is dimmed.",
            };
            bar = bar.child(text(hint).font(ui::LABEL).color(p.muted));
        }
        _ => {}
    }

    if e.selected.is_some() {
        bar = bar.child(el().grow(1.0)).child(
            ui::icon_label_button(p, "delete", &icons::TRASH, "Delete").on_press(|e: &mut Editor, _: &mut Tx| e.delete_selected()),
        );
    }
    bar.border(1.0, p.border)
}

fn apply_text(e: &mut Editor, f: impl Fn(&mut f32, &mut TextBox)) {
    if let Some(id) = e.selected {
        e.record();
        if let Some(Shape::Text { size, boxed, .. }) = e.doc.get_mut(id).map(|i| &mut i.shape) {
            f(size, boxed);
        }
        e.refresh();
    }
}

fn canvas(e: &Editor, p: ui::Pal, dw: f32, dh: f32) -> El {
    let cursor = match e.tool {
        Tool::Select => Cursor::Default,
        Tool::Text => Cursor::Text,
        _ => Cursor::Crosshair,
    };
    let mut image = el()
        .key("canvas")
        .role("image")
        .label("Screenshot")
        .size(dw, dh)
        .shadow(6.0, 24.0, p.shadow)
        .child(el().key("render").size(dw, dh).pixels_fit(&e.px, SurfaceFit::Stretch))
        .cursor(cursor)
        .drag_threshold(0.0)
        .on_drag(|e: &mut Editor, d: &mut Drag, _: &mut Tx| e.drag(d));

    // Selection outline.
    if let Some(item) = e.selected.and_then(|id| e.doc.get(id)) {
        let r = e.to_view(item.bounds(e.doc.scale), dw).inset(-4.0);
        image = image.child(
            el().key("selection").absolute(r.x as f32, r.y as f32).size(r.w as f32, r.h as f32)
                .radius(radius::SM).border(1.5, p.accent),
        );
    }

    // Crop frame and the dimmed outside.
    if e.tool == Tool::Crop {
        if let Some(c) = e.doc.crop {
            let r = e.to_view(c, dw);
            let (x, y, rw, rh) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
            let dim = Color::srgba(0x00_00_00_8C);
            image = image
                .child(el().key("dim-t").absolute(0.0, 0.0).size(dw, y.max(0.0)).fill(dim))
                .child(el().key("dim-b").absolute(0.0, y + rh).size(dw, (dh - y - rh).max(0.0)).fill(dim))
                .child(el().key("dim-l").absolute(0.0, y).size(x.max(0.0), rh).fill(dim))
                .child(el().key("dim-r").absolute(x + rw, y).size((dw - x - rw).max(0.0), rh).fill(dim))
                .child(el().key("crop").absolute(x, y).size(rw, rh).border(2.0, Color::WHITE))
                .child(
                    el().key("crop-size").absolute(x, (y - 26.0).max(2.0)).h(22.0).px(8.0).center().radius(radius::SM)
                        .fill(Color::srgba(0x00_00_00_B0))
                        .child(text(format!("{} × {}", c.w.round(), c.h.round())).font(ui::SMALL).color(Color::WHITE)),
                );
        }
    }

    el().key("stage").grow(1.0).min_h(0.0).center().fill(p.bg).child(image)
}

fn background_panel(e: &Editor, p: ui::Pal) -> El {
    let bg = e.doc.background.clone().unwrap_or_default();
    let mut grads = row().key("gradients").gap(8.0).flex_wrap();
    for (i, (name, a, b)) in GRADIENTS.iter().enumerate() {
        let (a, b) = (*a, *b);
        let on = bg.fill == BackgroundFill::Gradient(a, b);
        grads = grads.child(
            el().key(format!("grad-{i}"))
                .role("radio")
                .checked(on)
                .label(*name)
                .help(*name)
                .size(44.0, 32.0)
                .radius(radius::MD)
                .fill(ui::rgba_color(a).mix(ui::rgba_color(b), 0.5))
                .border(2.0, if on { p.accent } else { Color::TRANSPARENT })
                .child(el().absolute(4.0, 4.0).size(16.0, 16.0).radius(8.0).fill(ui::rgba_color(a)))
                .child(el().absolute(24.0, 12.0).size(16.0, 16.0).radius(8.0).fill(ui::rgba_color(b)))
                .on_press(move |e: &mut Editor, _: &mut Tx| e.set_background(|bg| bg.fill = BackgroundFill::Gradient(a, b))),
        );
    }
    let solid = [snapr_annotate::Rgba::rgb(0xFF, 0xFF, 0xFF), snapr_annotate::Rgba::rgb(0x1C, 0x1C, 0x1E), snapr_annotate::Rgba::rgb(0xF2, 0xF2, 0xF7)];
    for (i, c) in solid.iter().enumerate() {
        let c = *c;
        let on = bg.fill == BackgroundFill::Solid(c);
        grads = grads.child(
            el().key(format!("solid-{i}")).role("radio").checked(on).label("Solid colour").size(44.0, 32.0).radius(radius::MD)
                .fill(ui::rgba_color(c)).border(2.0, if on { p.accent } else { p.border })
                .on_press(move |e: &mut Editor, _: &mut Tx| e.set_background(|bg| bg.fill = BackgroundFill::Solid(c))),
        );
    }
    let on_clear = bg.fill == BackgroundFill::Transparent;
    grads = grads.child(
        el().key("clear-bg").role("radio").checked(on_clear).label("Transparent").help("Transparent").size(44.0, 32.0).radius(radius::MD)
            .fill(p.raised).border(2.0, if on_clear { p.accent } else { p.border }).center()
            .child(icon(&icons::EYE_OFF, 14.0).color(p.muted))
            .on_press(|e: &mut Editor, _: &mut Tx| e.set_background(|bg| bg.fill = BackgroundFill::Transparent)),
    );

    let paddings = [0.0, 24.0, 48.0, 80.0];
    let pad_sel = paddings.iter().position(|v| (*v - bg.padding).abs() < 1.0).unwrap_or(2);
    let radii = [0.0, 6.0, 12.0, 20.0];
    let rad_sel = radii.iter().position(|v| (*v - bg.radius).abs() < 1.0).unwrap_or(2);
    let label = |t: &str| text(t).font(ui::LABEL).color(p.muted);

    col()
        .key("bg-panel")
        .w(SIDE)
        .padding(16.0)
        .gap(space::S3)
        .fill(p.panel)
        .border(1.0, p.border)
        .child(text("Background").font(ui::SECTION).color(p.text))
        .child(grads)
        .child(label("Padding"))
        .child(ui::segmented(p, "padding", &["None", "S", "M", "L"], pad_sel, move |e: &mut Editor, i, _| {
            e.set_background(|bg| bg.padding = paddings[i])
        }))
        .child(label("Corners"))
        .child(ui::segmented(p, "radius", &["Square", "S", "M", "L"], rad_sel, move |e: &mut Editor, i, _| {
            e.set_background(|bg| bg.radius = radii[i])
        }))
        .child(
            row().key("shadow-row").justify_between().center_y()
                .child(label("Shadow"))
                .child(ui::switch(p, "shadow", bg.shadow).on_press(|e: &mut Editor, _: &mut Tx| e.set_background(|bg| bg.shadow = !bg.shadow))),
        )
}

fn status_bar(e: &Editor, p: ui::Pal, fit: f32, with_actions: bool) -> El {
    let (w, h) = (e.out.0, e.out.1);
    let msg = e.status.clone().unwrap_or_default();
    let bar = row()
        .key("status")
        .h(if with_actions { STATUS_ACTIONS } else { STATUS })
        .px(16.0)
        .gap(16.0)
        .center_y()
        .fill(p.panel)
        .border(1.0, p.border)
        .child(text(format!("{w} × {h} px")).font(ui::SMALL).color(p.muted))
        .child(text(format!("{}%", (fit * 100.0).round())).font(ui::SMALL).color(p.muted))
        .child(el().grow(1.0))
        .child(text(msg).font(ui::SMALL).color(p.text));
    if with_actions { bar.child(actions(e, p)) } else { bar }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        let img = RgbaImage::from_pixel(200, 100, image::Rgba([255, 255, 255, 255]));
        Editor::new(Arc::new(img), 2.0, None)
    }

    fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32), w: f32, h: f32) {
        let a = e.to_doc(from.0, from.1, w, h);
        e.press(a);
        let b = e.to_doc(to.0, to.1, w, h);
        e.drag_to(b);
        e.release();
    }

    #[test]
    fn drawing_maps_view_points_to_image_pixels() {
        let mut e = editor();
        e.tool = Tool::Rect;
        // Shown at half size: 100 x 50 points for 200 x 100 pixels.
        drag(&mut e, (10.0, 10.0), (30.0, 20.0), 100.0, 50.0);
        assert_eq!(e.doc.items.len(), 1);
        match &e.doc.items[0].shape {
            Shape::Rect { rect, .. } => assert_eq!(*rect, Rect::new(20.0, 20.0, 40.0, 20.0)),
            s => panic!("{s:?}"),
        }
        e.undo();
        assert!(e.doc.items.is_empty());
    }

    #[test]
    fn a_click_without_movement_leaves_no_shape() {
        let mut e = editor();
        e.tool = Tool::Arrow;
        drag(&mut e, (10.0, 10.0), (10.0, 10.0), 200.0, 100.0);
        assert!(e.doc.items.is_empty());
    }

    #[test]
    fn counters_number_themselves_and_text_follows_the_field() {
        let mut e = editor();
        e.tool = Tool::Counter;
        drag(&mut e, (10.0, 10.0), (10.0, 10.0), 200.0, 100.0);
        drag(&mut e, (50.0, 10.0), (50.0, 10.0), 200.0, 100.0);
        let ns: Vec<u32> = e.doc.items.iter().filter_map(|i| if let Shape::Counter { n, .. } = i.shape { Some(n) } else { None }).collect();
        assert_eq!(ns, vec![1, 2]);

        e.tool = Tool::Text;
        drag(&mut e, (100.0, 50.0), (100.0, 50.0), 200.0, 100.0);
        assert!(e.selected_text().is_some());
        e.edit = TextEdit::new("Hello");
        assert!(sync_text(&mut e));
        assert_eq!(e.selected_text(), Some("Hello"));
    }

    #[test]
    fn crop_and_background_change_the_output() {
        let mut e = editor();
        e.set_tool(Tool::Crop);
        drag(&mut e, (20.0, 10.0), (120.0, 60.0), 200.0, 100.0);
        e.set_tool(Tool::Select);
        assert_eq!(e.output().dimensions(), (100, 50));
        e.toggle_background();
        let pad = (Background::default().padding * 2.0).round() as u32;
        assert_eq!(e.output().dimensions(), (100 + 2 * pad, 50 + 2 * pad));
    }
}
