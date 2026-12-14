//! `snapr --preview NAME`: one screen with sample data, without global shortcuts, the tray or
//! screen access. Used during development and for headless snapshots on CI:
//! `snapr --preview editor --snap editor.png`.

use std::sync::Arc;
use std::time::Duration;

use image::RgbaImage;
use rune::AppSpec;
use snapr_annotate::{ArrowStyle, Background, Shape, Style, TextBox};
use snapr_core::{Point, Rect};
use snapr_history::Kind;

use crate::{editor, history_win, picker, quick, settings_win, video_editor};

pub const NAMES: [&str; 7] = ["editor", "editor-background", "settings", "history", "picker", "quick", "video-editor"];

/// A sample "screenshot": a window with a sidebar, a header and some cards.
pub fn sample(w: u32, h: u32) -> RgbaImage {
    let mut img = RgbaImage::from_pixel(w, h, image::Rgba([246, 247, 249, 255]));
    let fill = |img: &mut RgbaImage, x: u32, y: u32, rw: u32, rh: u32, c: [u8; 4]| {
        for yy in y..(y + rh).min(h) {
            for xx in x..(x + rw).min(w) {
                img.put_pixel(xx, yy, image::Rgba(c));
            }
        }
    };
    fill(&mut img, 0, 0, w, h / 12, [32, 34, 40, 255]);
    fill(&mut img, 0, h / 12, w / 5, h, [229, 231, 236, 255]);
    for i in 0..6 {
        fill(&mut img, w / 40, h / 12 + 30 + i * (h / 14), w / 7, h / 40, [200, 203, 210, 255]);
    }
    let colors = [[79, 140, 255, 255], [255, 149, 0, 255], [52, 199, 89, 255], [191, 90, 242, 255]];
    for (i, c) in colors.iter().enumerate() {
        let i = i as u32;
        let (x, y) = (w / 5 + 40 + (i % 2) * (w * 2 / 5 - 20), h / 12 + 40 + (i / 2) * (h * 2 / 5));
        fill(&mut img, x, y, w * 2 / 5 - 60, h * 2 / 5 - 40, [255, 255, 255, 255]);
        fill(&mut img, x + 20, y + 20, w / 10, h / 14, *c);
        for l in 0..3 {
            fill(&mut img, x + 20, y + 40 + h / 14 + l * 26, (w / 4).saturating_sub(l * 40), 12, [214, 217, 223, 255]);
        }
    }
    img
}

fn sample_editor(background: bool) -> editor::Editor {
    let mut e = editor::Editor::new(Arc::new(sample(1600, 1000)), 2.0, None);
    let red = snapr_annotate::PALETTE[0];
    let style = Style { color: red, width: 4.0 };
    e.doc.add(Shape::Arrow { from: Point::new(1180.0, 760.0), to: Point::new(930.0, 560.0), style: ArrowStyle::Standard }, style);
    e.doc.add(Shape::Rect { rect: Rect::new(860.0, 120.0, 640.0, 340.0), filled: false }, style);
    e.doc.add(Shape::Counter { at: Point::new(860.0, 120.0), n: 1 }, style);
    e.doc.add(Shape::Counter { at: Point::new(370.0, 520.0), n: 2 }, style);
    e.doc.add(Shape::Text { at: Point::new(1080.0, 800.0), text: "New layout".into(), size: 24.0, boxed: TextBox::Filled }, style);
    e.doc.add(Shape::Blur { rect: Rect::new(400.0, 140.0, 360.0, 120.0) }, style);
    if background {
        e.doc.background = Some(Background::default());
        e.panel = true;
    }
    e.tool = editor::Tool::Arrow;
    e.refresh();
    e
}

/// `rest` is the command line after `--preview NAME`, passed on to Rune (`--snap out.png`).
pub fn run(name: &str, rest: Vec<String>) {
    match name {
        "editor" | "editor-background" => {
            let spec = AppSpec {
                fonts: crate::FONTS,
                poll: Some(editor::poll),
                on_key: Some(editor::on_key),
                ..AppSpec::without_init("Snapr Editor", (1180.0, 760.0), editor::view)
            };
            spec.with_state(sample_editor(name == "editor-background")).args(rest).run();
        }
        "settings" => {
            let spec = AppSpec { fonts: crate::FONTS, ..AppSpec::without_init("Snapr Settings", (780.0, 560.0), settings_win::view) };
            spec.with_state(settings_win::SettingsWin::load()).args(rest).run();
        }
        "history" => {
            let mut w = history_win::HistoryWin::default();
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let kinds = [Kind::Screenshot, Kind::Window, Kind::Video, Kind::Scrolling, Kind::Gif, Kind::Screenshot, Kind::Screenshot, Kind::Window];
            for (i, kind) in kinds.into_iter().enumerate() {
                let img = sample(640, 400);
                w.rows.push(history_win::Row {
                    entry: snapr_history::Entry {
                        id: format!("sample-{i}"),
                        kind,
                        created: now.saturating_sub(i as u64 * 4000),
                        width: 1600,
                        height: 1000,
                        file: format!("sample-{i}.png"),
                        saved_to: None,
                    },
                    thumb: Some(crate::ui::pixels(&snapr_history::thumbnail(&img, 400))),
                    path: std::env::temp_dir().join(format!("sample-{i}.png")),
                });
            }
            let spec = AppSpec { fonts: crate::FONTS, ..AppSpec::without_init("Snapr History", (880.0, 640.0), history_win::view) };
            spec.with_state(w).args(rest).run();
        }
        "picker" => {
            let shot = snapr_capture::capture_all().ok().and_then(|mut v| (!v.is_empty()).then(|| v.remove(0)));
            let Some(shot) = shot else {
                eprintln!("no display to preview");
                return;
            };
            let windows = snapr_capture::windows().unwrap_or_default();
            let mut s = picker::Picker::new(picker::Mode::AllInOne, Arc::new(shot), Arc::new(windows));
            let size = s.size;
            s.sel = Some(Rect::new(size.0 as f64 * 0.28, size.1 as f64 * 0.22, size.0 as f64 * 0.38, size.1 as f64 * 0.4));
            s.adjusting = true;
            s.pointer = Some((size.0 * 0.66, size.1 * 0.62));
            let spec = AppSpec { fonts: crate::FONTS, ..AppSpec::without_init("Snapr Picker", size, picker::view) };
            spec.with_state(s).args(rest).run();
        }
        "quick" => {
            let mut q = quick::Quick::default();
            let img = Arc::new(sample(1600, 1000));
            let mut a = quick::Card::image(img.clone(), 2.0, "a".into(), Kind::Screenshot, "a.png".into(), None);
            a.id = 1;
            a.hovered = true;
            let mut b = quick::Card::recording(&sample(1280, 720), "b".into(), Kind::Video, "b.mp4".into(), Duration::from_secs(14));
            b.id = 2;
            q.cards = vec![b, a];
            let spec = AppSpec { fonts: crate::FONTS, ..AppSpec::without_init("Snapr Quick Access", (quick::WIDTH + 24.0, 400.0), quick::view) };
            spec.with_state(q).args(rest).run();
        }
        "video-editor" => {
            let path = std::env::temp_dir().join(format!("snapr-preview-{}.mp4", std::process::id()));
            if let Err(e) = sample_video(&path) {
                eprintln!("couldn't make a sample video: {e}");
                return;
            }
            let info = match snapr_video::VideoReader::open(&path) {
                Ok(r) => r.info().clone(),
                Err(e) => return eprintln!("couldn't open the sample video: {e}"),
            };
            let mut v = video_editor::VideoEditor::new(info, None, snapr_core::VideoQuality::Medium);
            v.playhead = Duration::from_millis(5200);
            v.edit.set_trim(Duration::from_millis(600), Duration::from_millis(7400));
            v.edit.split(Duration::from_millis(3000));
            v.edit.split(Duration::from_millis(4200));
            v.edit.toggle(1);
            v.load_now();
            let spec = AppSpec {
                fonts: crate::FONTS,
                poll: Some(video_editor::poll),
                on_key: Some(video_editor::on_key),
                ..AppSpec::without_init("Snapr Video Editor", (1240.0, 820.0), video_editor::view)
            };
            spec.with_state(v).args(rest).run();
            let _ = std::fs::remove_file(&path);
        }
        other => eprintln!("unknown preview {other:?}; try one of: {}", NAMES.join(", ")),
    }
}

/// An 8-second sample recording: the sample screenshot with a pointer that moves across it.
fn sample_video(path: &std::path::Path) -> Result<(), snapr_record::RecordError> {
    use snapr_record::{Encoder, Frame, Mp4Encoder};
    let (w, h, fps) = (1280u32, 800u32, 15u32);
    let base = sample(w, h);
    let mut enc = Mp4Encoder::create(path, w, h, fps)?;
    for i in 0..fps * 8 {
        let mut img = base.clone();
        let t = i as f32 / (fps * 8) as f32;
        let (cx, cy) = ((200.0 + t * 800.0) as u32, (500.0 - (t * 6.0).sin() * 200.0) as u32);
        for y in cy..(cy + 28).min(h) {
            for x in cx..(cx + 28).min(w) {
                if (x - cx) + (y - cy) < 30 {
                    img.put_pixel(x, y, image::Rgba([255, 69, 58, 255]));
                }
            }
        }
        enc.push(&Frame { image: Arc::new(img), at: Duration::from_millis(i as u64 * 1000 / fps as u64) })?;
    }
    Box::new(enc).finish()?;
    Ok(())
}
