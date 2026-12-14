//! The video editor: one window per recording to trim it, cut parts out, crop it and change its
//! speed, then save, copy or export it as MP4 or GIF at a chosen size, frame rate and
//! compression, with the file size estimated before anything is written.
//!
//! Frames come from `snapr-video` on worker threads: a player that shows the frame under the
//! playhead and plays the edit in real time, one that decodes the timeline's filmstrip, and
//! short-lived ones for the size estimate and the export. They post results to an inbox the
//! window's `poll` drains.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use image::RgbaImage;
use rune::tok::{radius, space};
use rune::{
    AppSpec, Color, Cursor, Cx, Drag, El, FileDialogOptions, Key, KeyEvent, Phase, Pixels, SurfaceFit, Tx, WindowSpec, col,
    el, icon, row, text,
};
use snapr_core::Rect;
use snapr_history::Kind;
use snapr_video::{Edit, ExportOptions, ExportResult, Format, FrameRate, Resolution, VideoInfo, VideoQuality, VideoReader};

use crate::app::{self, main_do};
use crate::{icons, ui};

/// Speeds offered in the toolbar.
const SPEEDS: [(f32, &str); 5] = [(0.5, "0.5×"), (1.0, "1×"), (1.5, "1.5×"), (2.0, "2×"), (4.0, "4×")];
/// Crop shapes: label and width / height.
const ASPECTS: [(&str, Option<f64>); 5] = [("Free", None), ("16:9", Some(16.0 / 9.0)), ("4:3", Some(4.0 / 3.0)), ("1:1", Some(1.0)), ("9:16", Some(9.0 / 16.0))];
/// Pictures in the timeline's filmstrip.
const THUMBS: usize = 16;
/// How long the size estimate waits for changes to settle.
const ESTIMATE_DELAY: Duration = Duration::from_millis(450);
/// Trim handles catch the pointer this close, in points.
const HANDLE_REACH: f32 = 12.0;

// ---------------------------------------------------------------------------------------------
// Worker threads and their inbox

#[derive(Default)]
struct Inbox {
    /// The newest frame and the source time it shows.
    frame: Option<(Duration, RgbaImage)>,
    /// Playback reached the end of the edit.
    ended: bool,
    thumbs: Vec<(usize, RgbaImage)>,
    /// Estimate generation and its result.
    estimate: Option<(u64, Result<u64, String>)>,
    progress: Option<f32>,
    done: Option<Result<ExportResult, String>>,
    error: Option<String>,
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    waker: Mutex<Option<rune::Waker>>,
}

impl Shared {
    fn send(&self, f: impl FnOnce(&mut Inbox)) {
        f(&mut self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(w) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w();
        }
    }
}

enum Cmd {
    /// Show the frame at a source time.
    Show(Duration),
    /// Play the edit from a source time.
    Play(Duration, Edit),
    Pause,
}

/// Frames larger than this are halved for the screen; exports always use full frames.
fn preview(img: RgbaImage) -> RgbaImage {
    let mut img = img;
    while img.width() > 1920 || img.height() > 1200 {
        img = half(&img);
    }
    img
}

/// Halves an image with a 2 × 2 box filter.
fn half(src: &RgbaImage) -> RgbaImage {
    let (w, h) = ((src.width() / 2).max(1), (src.height() / 2).max(1));
    let (sw, raw) = (src.width() as usize, src.as_raw());
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h as usize {
        let (r0, r1) = (2 * y * sw * 4, ((2 * y + 1).min(src.height() as usize - 1)) * sw * 4);
        for x in 0..w as usize {
            let (c0, c1) = (2 * x * 4, ((2 * x + 1).min(sw - 1)) * 4);
            for k in 0..4 {
                let sum = raw[r0 + c0 + k] as u32 + raw[r0 + c1 + k] as u32 + raw[r1 + c0 + k] as u32 + raw[r1 + c1 + k] as u32;
                out[(y * w as usize + x) * 4 + k] = ((sum + 2) / 4) as u8;
            }
        }
    }
    RgbaImage::from_raw(w, h, out).unwrap_or_else(|| RgbaImage::new(w, h))
}

/// Owns a decoder; shows single frames and plays the edit at real speed.
fn player(path: PathBuf, rx: Receiver<Cmd>, shared: Arc<Shared>) {
    let mut reader = match VideoReader::open(&path) {
        Ok(r) => r,
        Err(e) => return shared.send(|i| i.error = Some(e.to_string())),
    };
    let mut next = rx.recv().ok();
    while let Some(mut cmd) = next.take() {
        // Only the newest command matters.
        while let Ok(c) = rx.try_recv() {
            cmd = c;
        }
        match cmd {
            Cmd::Pause => {}
            Cmd::Show(t) => match reader.frame_at(t) {
                Ok(d) => {
                    let img = preview(d.image);
                    shared.send(|i| i.frame = Some((t, img)));
                }
                Err(e) => shared.send(|i| i.error = Some(e.to_string())),
            },
            Cmd::Play(from, edit) => {
                next = play(&mut reader, from, &edit, &rx, &shared);
                continue;
            }
        }
        next = rx.recv().ok();
    }
}

/// Plays until the end of the edit or the next command, which it returns.
fn play(reader: &mut VideoReader, from: Duration, edit: &Edit, rx: &Receiver<Cmd>, shared: &Shared) -> Option<Cmd> {
    let end = edit.output_duration();
    let start = edit.next_kept(from).and_then(|t| edit.to_output(t)).unwrap_or_default();
    let clock = Instant::now();
    let mut shown = None;
    loop {
        match rx.try_recv() {
            Ok(c) => return Some(c),
            Err(TryRecvError::Disconnected) => return None,
            Err(TryRecvError::Empty) => {}
        }
        let out = start + clock.elapsed();
        if out >= end {
            shared.send(|i| i.ended = true);
            return rx.recv().ok();
        }
        let src = edit.to_source(out);
        let index = reader.index_at(src);
        if shown != Some(index) {
            // Seeking forward keeps decoding from where the decoder is, skipping the colour
            // conversion of frames that are already late.
            if let Err(e) = reader.seek(index) {
                shared.send(|i| i.error = Some(e.to_string()));
                return rx.recv().ok();
            }
            match reader.read() {
                Ok(Some(d)) => {
                    let img = preview(d.image);
                    shared.send(|i| i.frame = Some((src, img)));
                }
                Ok(None) => {}
                Err(e) => {
                    shared.send(|i| i.error = Some(e.to_string()));
                    return rx.recv().ok();
                }
            }
            shown = Some(index);
        }
        // Sleep until the next frame is due, but stay responsive.
        let next_src = reader.times().get(index + 1).copied().unwrap_or(edit.duration);
        let now = start + clock.elapsed();
        let wait = match edit.to_output(next_src) {
            Some(o) if o > now => (o - now).min(Duration::from_millis(40)),
            _ => Duration::from_millis(4),
        };
        match rx.recv_timeout(wait) {
            Ok(c) => return Some(c),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Decodes the filmstrip, one picture every `duration / THUMBS`.
fn filmstrip(path: &Path, mut each: impl FnMut(usize, RgbaImage)) {
    let Ok(mut reader) = VideoReader::open(path) else { return };
    let d = reader.info().duration;
    for i in 0..THUMBS {
        let t = d.mul_f64((i as f64 + 0.5) / THUMBS as f64);
        if let Ok(f) = reader.frame_at(t) {
            each(i, snapr_history::thumbnail(&f.image, 160));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// State

#[derive(Clone, Debug, PartialEq)]
pub enum Estimate {
    Waiting,
    Bytes(u64),
    Failed(String),
}

#[derive(Clone, Debug)]
enum Target {
    Save(PathBuf),
    Copy(PathBuf),
}

struct Job {
    target: Target,
    progress: f32,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    Scrub,
    TrimStart,
    TrimEnd,
    /// Drawing a new crop from a point, in source pixels.
    CropNew(f64, f64),
    /// Moving the crop; its rectangle when the drag began.
    CropMove(Rect),
}

pub struct VideoEditor {
    pub info: VideoInfo,
    entry: Option<String>,
    pub edit: Edit,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// The edit before the current drag.
    before_drag: Option<Edit>,
    /// Source time under the playhead.
    pub playhead: Duration,
    pub playing: bool,
    frame: Option<Pixels>,
    thumbs: Vec<Option<Pixels>>,
    pub crop_mode: bool,
    aspect: usize,
    gesture: Option<Gesture>,
    pub opts: ExportOptions,
    pub estimate: Estimate,
    estimate_gen: u64,
    estimate_due: Option<Instant>,
    estimate_cancel: Arc<AtomicBool>,
    job: Option<Job>,
    saved: Option<PathBuf>,
    status: Option<String>,
    shared: Arc<Shared>,
    cmd: Option<Sender<Cmd>>,
    started: bool,
    thumbs_pending: bool,
}

static GENERATION: AtomicU64 = AtomicU64::new(1);

impl VideoEditor {
    pub fn new(info: VideoInfo, entry: Option<String>, quality: VideoQuality) -> VideoEditor {
        let edit = Edit::new(info.duration);
        let opts = ExportOptions { quality, ..ExportOptions::original(info.format) };
        VideoEditor {
            edit,
            undo: Vec::new(),
            redo: Vec::new(),
            before_drag: None,
            playhead: Duration::ZERO,
            playing: false,
            frame: None,
            thumbs: vec![None; THUMBS],
            crop_mode: false,
            aspect: 0,
            gesture: None,
            opts,
            estimate: Estimate::Waiting,
            estimate_gen: 0,
            estimate_due: Some(Instant::now()),
            estimate_cancel: Arc::new(AtomicBool::new(false)),
            job: None,
            saved: None,
            status: None,
            shared: Arc::new(Shared::default()),
            cmd: None,
            started: false,
            thumbs_pending: true,
            info,
            entry,
        }
    }

    /// Starts the player and the filmstrip. Runs on the first poll.
    fn start(&mut self) {
        self.started = true;
        let (tx, rx) = mpsc::channel();
        let (path, shared) = (self.info.path.clone(), self.shared.clone());
        std::thread::spawn(move || player(path, rx, shared));
        let _ = tx.send(Cmd::Show(Duration::ZERO));
        self.cmd = Some(tx);
        let (path, shared) = (self.info.path.clone(), self.shared.clone());
        std::thread::spawn(move || {
            filmstrip(&path, |i, img| shared.send(|b| b.thumbs.push((i, img))));
            shared.send(|b| b.thumbs.push((usize::MAX, RgbaImage::new(1, 1))));
        });
    }

    /// Decodes the first frame, the filmstrip and the estimate right away, for previews.
    pub fn load_now(&mut self) {
        self.started = true;
        self.thumbs_pending = false;
        if let Ok(mut r) = VideoReader::open(&self.info.path)
            && let Ok(f) = r.frame_at(self.playhead)
        {
            self.frame = Some(ui::pixels(&preview(f.image)));
        }
        filmstrip(&self.info.path, |i, img| self.thumbs[i] = Some(ui::pixels(&img)));
        self.estimate_due = None;
        self.estimate = match snapr_video::estimate(&self.info.path, &self.edit, &self.opts, &AtomicBool::new(false)) {
            Ok(b) => Estimate::Bytes(b),
            Err(e) => Estimate::Failed(e.to_string()),
        };
    }

    fn send(&self, c: Cmd) {
        if let Some(tx) = &self.cmd {
            let _ = tx.send(c);
        }
    }

    fn busy(&self) -> bool {
        self.playing || self.job.is_some() || self.thumbs_pending || self.estimate == Estimate::Waiting
    }

    // -----------------------------------------------------------------------------------------
    // Playback

    fn show(&mut self, t: Duration) {
        self.playhead = t.min(self.info.duration);
        if self.playing {
            self.send(Cmd::Play(self.playhead, self.edit.clone()));
        } else {
            self.send(Cmd::Show(self.playhead));
        }
    }

    pub fn toggle_play(&mut self) {
        if self.playing {
            self.pause();
            return;
        }
        let kept = self.edit.kept();
        let Some(first) = kept.first().map(|r| r.0) else { return };
        let last_end = kept.last().map(|r| r.1).unwrap_or_default();
        // From the start when the playhead is at the end or past the last kept part.
        let from = match self.edit.next_kept(self.playhead) {
            Some(t) if t + Duration::from_millis(50) < last_end => t,
            _ => first,
        };
        self.playhead = from;
        self.playing = true;
        self.send(Cmd::Play(from, self.edit.clone()));
    }

    fn pause(&mut self) {
        self.playing = false;
        self.send(Cmd::Pause);
    }

    /// One frame back or forward.
    fn step(&mut self, frames: i64) {
        self.pause();
        let fps = self.info.fps.max(1.0);
        let t = self.playhead.as_secs_f64() + frames as f64 / fps;
        self.show(Duration::from_secs_f64(t.clamp(0.0, self.info.duration.as_secs_f64())));
    }

    fn nudge(&mut self, secs: f64) {
        self.pause();
        let t = (self.playhead.as_secs_f64() + secs).clamp(0.0, self.info.duration.as_secs_f64());
        self.show(Duration::from_secs_f64(t));
    }

    // -----------------------------------------------------------------------------------------
    // Editing

    /// Changes the edit with undo, then refreshes playback and the estimate.
    fn change(&mut self, f: impl FnOnce(&mut Edit)) {
        let before = self.edit.clone();
        f(&mut self.edit);
        if self.edit != before {
            self.undo.push(before);
            self.redo.clear();
            self.edited();
        }
    }

    fn edited(&mut self) {
        if self.playing {
            self.send(Cmd::Play(self.playhead, self.edit.clone()));
        }
        self.schedule_estimate();
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.edit, prev));
            self.edited();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.edit, next));
            self.edited();
        }
    }

    pub fn split(&mut self) {
        let t = self.playhead;
        let mut ok = false;
        self.change(|e| ok = e.split(t));
        if !ok {
            self.set_status("Move the playhead away from the ends of the part to split it");
        }
    }

    /// Cuts the part under the playhead out, or brings it back.
    pub fn toggle_part(&mut self) {
        let i = self.edit.segment_at(self.playhead);
        if self.edit.segments.len() == 1 {
            self.set_status("Split the video first (S), then cut the part you don't want");
            return;
        }
        let cutting = self.edit.segments[i].keep;
        let others_kept = self.edit.segments.iter().enumerate().any(|(j, s)| j != i && s.keep);
        if cutting && !others_kept {
            self.set_status("At least one part has to stay");
            return;
        }
        self.change(|e| e.toggle(i));
    }

    pub fn set_in(&mut self) {
        let t = self.playhead;
        self.change(|e| e.set_trim_start(t));
    }

    pub fn set_out(&mut self) {
        let t = self.playhead;
        self.change(|e| e.set_trim_end(t));
    }

    fn set_speed(&mut self, speed: f32) { self.change(|e| e.speed = speed); }

    fn set_crop_mode(&mut self, on: bool) {
        self.crop_mode = on;
        if on && self.edit.crop.is_none() {
            self.set_status("Drag over the video to choose the area to keep");
        }
    }

    fn reset_crop(&mut self) { self.change(|e| e.crop = None); }

    fn set_aspect(&mut self, i: usize) {
        self.aspect = i;
        let Some(ratio) = ASPECTS[i].1 else { return };
        // Fit the largest rectangle of that shape inside the current crop or the frame.
        let base = self.edit.crop.unwrap_or(Rect::new(0.0, 0.0, self.info.width as f64, self.info.height as f64));
        let (w, h) = if base.w / base.h > ratio { (base.h * ratio, base.h) } else { (base.w, base.w / ratio) };
        let c = base.center();
        let r = Rect::new(c.x - w / 2.0, c.y - h / 2.0, w, h);
        self.change(|e| e.crop = Some(r));
    }

    fn set_opts(&mut self, f: impl FnOnce(&mut ExportOptions)) {
        let before = self.opts;
        f(&mut self.opts);
        if self.opts != before {
            self.schedule_estimate();
        }
    }

    // -----------------------------------------------------------------------------------------
    // Gestures

    fn timeline_drag(&mut self, d: &Drag) {
        let w = d.w.max(1.0);
        let duration = self.info.duration;
        let to_time = |x: f32| duration.mul_f64((x / w).clamp(0.0, 1.0) as f64);
        match d.phase {
            Phase::Down => {
                let x_in = self.edit.trim_start.as_secs_f64() / self.info.duration.as_secs_f64().max(1e-9) * w as f64;
                let x_out = self.edit.trim_end.as_secs_f64() / self.info.duration.as_secs_f64().max(1e-9) * w as f64;
                let (din, dout) = ((d.x as f64 - x_in).abs(), (d.x as f64 - x_out).abs());
                self.gesture = Some(if din <= HANDLE_REACH as f64 && din <= dout {
                    Gesture::TrimStart
                } else if dout <= HANDLE_REACH as f64 {
                    Gesture::TrimEnd
                } else {
                    Gesture::Scrub
                });
                self.before_drag = Some(self.edit.clone());
                if self.playing && self.gesture == Some(Gesture::Scrub) {
                    self.pause();
                }
                self.timeline_move(to_time(d.x));
            }
            Phase::Move => self.timeline_move(to_time(d.x)),
            Phase::Up => {
                if d.cancelled() {
                    self.cancel_drag();
                } else {
                    self.end_drag();
                }
                self.gesture = None;
            }
        }
    }

    fn cancel_drag(&mut self) {
        if let Some(b) = self.before_drag.take() {
            self.edit = b;
        }
    }

    fn timeline_move(&mut self, t: Duration) {
        match self.gesture {
            Some(Gesture::TrimStart) => {
                self.edit.set_trim_start(t);
                self.show(self.edit.trim_start);
            }
            Some(Gesture::TrimEnd) => {
                self.edit.set_trim_end(t);
                self.show(self.edit.trim_end.saturating_sub(Duration::from_millis(1)));
            }
            _ => self.show(t),
        }
    }

    /// Records the drag's change for undo.
    fn end_drag(&mut self) {
        if let Some(before) = self.before_drag.take()
            && before != self.edit
        {
            self.undo.push(before);
            self.redo.clear();
            self.edited();
        }
    }

    fn crop_drag(&mut self, d: &Drag) {
        let (fw, fh) = (self.info.width as f64, self.info.height as f64);
        let to_px = |x: f32, y: f32| ((x / d.w.max(1.0)) as f64 * fw, (y / d.h.max(1.0)) as f64 * fh);
        let (px, py) = to_px(d.x, d.y);
        match d.phase {
            Phase::Down => {
                self.before_drag = Some(self.edit.clone());
                let inside = self.edit.crop.filter(|c| px >= c.x && px <= c.right() && py >= c.y && py <= c.bottom());
                self.gesture = Some(match inside {
                    Some(c) => Gesture::CropMove(c),
                    None => Gesture::CropNew(px, py),
                });
            }
            Phase::Move => {
                let (sx, sy) = to_px(d.start_x, d.start_y);
                match self.gesture {
                    Some(Gesture::CropMove(c)) => {
                        let x = (c.x + px - sx).clamp(0.0, fw - c.w);
                        let y = (c.y + py - sy).clamp(0.0, fh - c.h);
                        self.edit.crop = Some(Rect::new(x, y, c.w, c.h));
                    }
                    Some(Gesture::CropNew(ax, ay)) => {
                        self.edit.crop = new_crop((ax, ay), (px, py), ASPECTS[self.aspect].1, (fw, fh));
                    }
                    _ => {}
                }
            }
            Phase::Up => {
                // A click without a drag leaves no tiny crop behind.
                if self.edit.crop.is_some_and(|c| c.w < 8.0 || c.h < 8.0) {
                    self.edit.crop = self.before_drag.as_ref().and_then(|b| b.crop);
                }
                if d.cancelled() {
                    self.cancel_drag();
                } else {
                    self.end_drag();
                }
                self.gesture = None;
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Estimate and export

    fn schedule_estimate(&mut self) {
        self.estimate_cancel.store(true, Ordering::Relaxed);
        self.estimate = Estimate::Waiting;
        self.estimate_due = Some(Instant::now() + ESTIMATE_DELAY);
    }

    fn run_estimate(&mut self) {
        self.estimate_due = None;
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        self.estimate_gen = generation;
        let cancel = Arc::new(AtomicBool::new(false));
        self.estimate_cancel = cancel.clone();
        let (path, edit, opts, shared) = (self.info.path.clone(), self.edit.clone(), self.opts, self.shared.clone());
        std::thread::spawn(move || {
            let r = snapr_video::estimate(&path, &edit, &opts, &cancel).map_err(|e| e.to_string());
            if !cancel.load(Ordering::Relaxed) {
                shared.send(|i| i.estimate = Some((generation, r)));
            }
        });
    }

    fn kind(&self) -> Kind {
        match self.opts.format {
            Format::Mp4 => Kind::Video,
            Format::Gif => Kind::Gif,
        }
    }

    fn start_job(&mut self, target: Target) {
        if self.job.is_some() {
            return;
        }
        if self.edit.kept().is_empty() {
            self.set_status("Every part is cut, so there's nothing to export");
            return;
        }
        let out = match &target {
            Target::Save(p) | Target::Copy(p) => p.clone(),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job { target, progress: 0.0, cancel: cancel.clone() });
        self.status = None;
        let (src, edit, opts, shared) = (self.info.path.clone(), self.edit.clone(), self.opts, self.shared.clone());
        std::thread::spawn(move || {
            let r = export_to(&src, &edit, &opts, &out, &shared, &cancel);
            shared.send(|i| i.done = Some(r));
        });
    }

    pub fn save(&mut self) {
        let s = app::settings();
        let ext = self.opts.format.extension();
        let path = match &self.saved {
            Some(p) if p.extension().and_then(|e| e.to_str()) == Some(ext) => p.clone(),
            _ => {
                if let Err(e) = std::fs::create_dir_all(&s.save_dir) {
                    return self.set_status(format!("Couldn't save: {e}"));
                }
                let stem = snapr_core::naming::file_stem(&s.file_name_template, snapr_core::naming::now(), 1, self.kind().label());
                snapr_core::naming::unique_path(&s.save_dir, &stem, ext)
            }
        };
        self.start_job(Target::Save(path));
    }

    fn save_as(&mut self, tx: &mut Tx) {
        let s = app::settings();
        let ext = self.opts.format.extension();
        let stem = snapr_core::naming::file_stem(&s.file_name_template, snapr_core::naming::now(), 1, self.kind().label());
        let options = FileDialogOptions {
            title: "Export Video".into(),
            directory: Some(s.save_dir.clone()),
            file_name: Some(format!("{stem}.{ext}")),
            filters: vec![match self.opts.format {
                Format::Mp4 => ("MP4 video".into(), vec!["mp4".into()]),
                Format::Gif => ("GIF animation".into(), vec!["gif".into()]),
            }],
            ..Default::default()
        };
        tx.save_file(options, |v: &mut VideoEditor, result, _: &mut Tx| match result {
            Ok(Some(mut path)) => {
                let ext = v.opts.format.extension();
                if path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()) != Some(ext.into()) {
                    path.set_extension(ext);
                }
                v.start_job(Target::Save(path));
            }
            Ok(None) => {}
            Err(err) => v.set_status(format!("Couldn't open the save dialog: {err:?}")),
        });
    }

    pub fn copy(&mut self) {
        let dir = std::env::temp_dir().join("snapr-export");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return self.set_status(format!("Couldn't copy: {e}"));
        }
        let stem = snapr_core::naming::file_stem("{date} at {time}", snapr_core::naming::now(), 1, "");
        let path = dir.join(format!("Snapr {}.{}", stem.trim(), self.opts.format.extension()));
        self.start_job(Target::Copy(path));
    }

    fn cancel_job(&mut self) {
        if let Some(j) = &self.job {
            j.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn finish_job(&mut self, result: Result<ExportResult, String>) {
        let Some(job) = self.job.take() else { return };
        match (result, job.target) {
            (Ok(r), Target::Save(path)) => {
                if let Some(id) = self.entry.clone() {
                    let p = path.clone();
                    std::thread::spawn(move || {
                        app::with_history(|h| h.mark_saved(&id, &p));
                    });
                }
                self.set_status(format!("Saved {} ({})", path.file_name().unwrap_or_default().to_string_lossy(), size_label(r.bytes)));
                self.saved = Some(path);
            }
            (Ok(r), Target::Copy(path)) => match app::copy_file(&path) {
                Ok(()) => self.set_status(format!("Copied to the clipboard ({})", size_label(r.bytes))),
                Err(e) => self.set_status(format!("Couldn't copy: {e}")),
            },
            (Err(e), _) if e == snapr_video::VideoError::Cancelled.to_string() => self.set_status("Export cancelled"),
            (Err(e), _) => self.set_status(format!("Couldn't export: {e}")),
        }
    }

    fn set_status(&mut self, s: impl Into<String>) { self.status = Some(s.into()); }

    /// Takes what the workers sent. Returns true when anything changed.
    fn drain(&mut self) -> bool {
        let inbox = std::mem::take(&mut *self.shared.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        let mut changed = false;
        if let Some((t, img)) = inbox.frame {
            self.frame = Some(ui::pixels(&img));
            if self.playing {
                self.playhead = t;
            }
            changed = true;
        }
        if inbox.ended && self.playing {
            self.playing = false;
            self.playhead = self.edit.kept().last().map(|r| r.1).unwrap_or(self.edit.trim_end);
            changed = true;
        }
        for (i, img) in inbox.thumbs {
            if i == usize::MAX {
                self.thumbs_pending = false;
            } else if let Some(slot) = self.thumbs.get_mut(i) {
                *slot = Some(ui::pixels(&img));
            }
            changed = true;
        }
        if let Some((generation, r)) = inbox.estimate
            && generation == self.estimate_gen
            && self.estimate_due.is_none()
        {
            self.estimate = match r {
                Ok(b) => Estimate::Bytes(b),
                Err(e) => Estimate::Failed(e),
            };
            changed = true;
        }
        if let Some(p) = inbox.progress
            && let Some(j) = &mut self.job
        {
            j.progress = p;
            changed = true;
        }
        if let Some(r) = inbox.done {
            self.finish_job(r);
            changed = true;
        }
        if let Some(e) = inbox.error {
            self.playing = false;
            self.thumbs_pending = false;
            self.set_status(e);
            changed = true;
        }
        changed
    }
}

/// Exports to a file beside `out` and moves it into place, so a failed export never leaves a
/// broken file or removes an earlier one.
fn export_to(src: &Path, edit: &Edit, opts: &ExportOptions, out: &Path, shared: &Shared, cancel: &AtomicBool) -> Result<ExportResult, String> {
    let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
    let part = out.with_extension(format!("snapr-part.{ext}"));
    let mut last = Instant::now();
    let mut progress = |p: f32| {
        if last.elapsed() >= Duration::from_millis(80) || p >= 1.0 {
            last = Instant::now();
            shared.send(|i| i.progress = Some(p));
        }
    };
    let r = snapr_video::export(src, edit, opts, &part, &mut progress, cancel).map_err(|e| e.to_string());
    match r {
        Ok(mut r) => {
            if let Err(e) = std::fs::rename(&part, out) {
                let _ = std::fs::remove_file(&part);
                return Err(e.to_string());
            }
            r.path = out.to_path_buf();
            Ok(r)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// A crop from corner `a` towards `b`, in a `frame`, keeping `ratio` (width / height) if given.
fn new_crop(a: (f64, f64), b: (f64, f64), ratio: Option<f64>, frame: (f64, f64)) -> Option<Rect> {
    let (bx, by) = (b.0.clamp(0.0, frame.0), b.1.clamp(0.0, frame.1));
    let (mut w, mut h) = ((bx - a.0).abs(), (by - a.1).abs());
    if let Some(r) = ratio {
        // Grow the shorter side to the shape, then shrink both to stay in the frame.
        if w / r > h { h = w / r } else { w = h * r }
        let room_w = if bx >= a.0 { frame.0 - a.0 } else { a.0 };
        let room_h = if by >= a.1 { frame.1 - a.1 } else { a.1 };
        let k = (room_w / w.max(1e-9)).min(room_h / h.max(1e-9)).min(1.0);
        w *= k;
        h *= k;
    }
    let x = if bx >= a.0 { a.0 } else { a.0 - w };
    let y = if by >= a.1 { a.1 } else { a.1 - h };
    (w >= 1.0 && h >= 1.0).then(|| Rect::new(x, y, w, h))
}

// ---------------------------------------------------------------------------------------------
// Window

/// Opens a recording in a new editor window. Reads the file on a worker thread first, since a
/// long GIF takes a moment to index.
pub fn edit(path: PathBuf, entry: Option<String>) {
    std::thread::spawn(move || match VideoReader::open(&path) {
        Ok(r) => {
            let info = r.info().clone();
            main_do(move |m, _| {
                m.editors += 1;
                open(info, entry, m.editors);
            });
        }
        Err(e) => main_do(move |m, _| m.toast(format!("Couldn't open the video: {e}"))),
    });
}

fn open(info: VideoInfo, entry: Option<String>, n: u32) {
    let v = VideoEditor::new(info, entry, app::settings().video_quality);
    let spec = AppSpec {
        fonts: crate::FONTS,
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((900.0, 620.0)),
        ..AppSpec::without_init("Snapr Video Editor", (1240.0, 820.0), view)
    };
    let handle = rune::open_window(WindowSpec::new(format!("snapr-video-{n}"), spec).state(v));
    crate::dock::track(handle.clone());
    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            if handle.is_closed() {
                return;
            }
            if handle.is_ready() {
                handle.focus();
                return;
            }
        }
        handle.focus();
    });
}

pub fn setup(v: &mut VideoEditor, waker: rune::Waker) {
    *v.shared.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
}

pub fn poll(v: &mut VideoEditor, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !v.started {
        v.start();
        changed = true;
    }
    changed |= v.drain();
    if let Some(due) = v.estimate_due {
        let now = Instant::now();
        if now >= due {
            v.run_estimate();
        } else {
            tx.wake_after(due - now);
        }
    }
    // Workers wake the window when they can; this keeps things moving where they can't.
    if v.busy() {
        tx.wake_after(Duration::from_millis(if v.playing { 15 } else { 60 }));
    }
    changed
}

pub fn on_key(v: &mut VideoEditor, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Command('z') if ev.mods.shift => v.redo(),
        Key::Command('z') => v.undo(),
        Key::Command('y') => v.redo(),
        Key::Command('c') => v.copy(),
        Key::Command('s') if ev.mods.shift => v.save_as(tx),
        Key::Command('s') => v.save(),
        Key::Left => {
            if ev.mods.shift { v.nudge(-1.0) } else { v.step(-1) }
        }
        Key::Right => {
            if ev.mods.shift { v.nudge(1.0) } else { v.step(1) }
        }
        Key::Home => {
            v.pause();
            v.show(v.edit.trim_start);
        }
        Key::End => {
            v.pause();
            v.show(v.edit.trim_end.saturating_sub(Duration::from_millis(1)));
        }
        Key::Backspace | Key::Delete => v.toggle_part(),
        Key::Escape if v.crop_mode => v.set_crop_mode(false),
        Key::Enter if v.crop_mode => v.set_crop_mode(false),
        Key::Escape if v.job.is_some() => v.cancel_job(),
        Key::Text(t) if !ev.mods.cmd => match t.to_ascii_lowercase().as_str() {
            " " | "k" => v.toggle_play(),
            "i" => v.set_in(),
            "o" => v.set_out(),
            "s" => v.split(),
            "c" => v.set_crop_mode(!v.crop_mode),
            "j" => v.step(-1),
            "l" => v.step(1),
            _ => return false,
        },
        _ => return false,
    }
    true
}

// ---------------------------------------------------------------------------------------------
// View

const TOP: f32 = 52.0;
const PROPS: f32 = 46.0;
const TRANSPORT: f32 = 48.0;
const TIMELINE: f32 = 92.0;
const STRIP: f32 = 56.0;
const STATUS: f32 = 30.0;
const SIDE: f32 = 300.0;
fn trim_color() -> Color { Color::srgb(0xFF_C4_2E) }

/// m:ss.t
pub fn timecode(d: Duration) -> String {
    let tenths = (d.as_millis() / 100) as u64;
    format!("{}:{:02}.{}", tenths / 600, (tenths / 10) % 60, tenths % 10)
}

/// "4.2 MB", "820 KB".
pub fn size_label(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1_000_000_000.0 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 10_000_000.0 {
        format!("{:.0} MB", b / 1e6)
    } else if b >= 1_000_000.0 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} KB", (b / 1e3).max(1.0))
    }
}

pub fn view(v: &VideoEditor, cx: &mut Cx<VideoEditor>) -> El {
    let p = ui::pal(ui::theme_dark(cx.system_dark()));
    let (w, h) = cx.window_size();
    let inset = cx.titlebar_inset();
    let stage_w = (w - SIDE).max(200.0);
    let stage_h = (h - TOP - PROPS - TRANSPORT - TIMELINE - STATUS).max(120.0);

    col()
        .key("video-editor")
        .w(w)
        .h(h)
        .fill(p.bg)
        .child(toolbar(v, p, inset))
        .child(props(v, p))
        .child(row().key("middle").h(stage_h).child(stage(v, p, stage_w, stage_h)).child(panel(v, p, stage_h)))
        .child(transport(v, p))
        .child(timeline(v, p, w))
        .child(status_bar(v, p))
}

fn dim_if(e: El, on: bool) -> El { e.opacity(if on { 1.0 } else { 0.4 }) }

fn toolbar(v: &VideoEditor, p: ui::Pal, inset: f32) -> El {
    let speed = SPEEDS.iter().position(|(s, _)| (s - v.edit.speed).abs() < 1e-3).unwrap_or(1);
    let labels: Vec<&str> = SPEEDS.iter().map(|(_, l)| *l).collect();
    let left = row()
        .key("left")
        .gap(space::S2)
        .center_y()
        .child(
            ui::icon_button(p, "crop", &icons::CROP, "Crop (C)", v.crop_mode)
                .on_press(|v: &mut VideoEditor, _: &mut Tx| v.set_crop_mode(!v.crop_mode)),
        )
        .child(ui::vsep(p))
        .child(dim_if(ui::icon_button(p, "undo", &icons::UNDO, "Undo", false), !v.undo.is_empty()).on_press(|v: &mut VideoEditor, _: &mut Tx| v.undo()))
        .child(dim_if(ui::icon_button(p, "redo", &icons::REDO, "Redo", false), !v.redo.is_empty()).on_press(|v: &mut VideoEditor, _: &mut Tx| v.redo()))
        .child(ui::vsep(p))
        .child(text("Speed").font(ui::LABEL).color(p.muted))
        .child(ui::segmented(p, "speed", &labels, speed, |v: &mut VideoEditor, i, _| v.set_speed(SPEEDS[i].0)));
    let busy = v.job.is_some();
    let actions = row()
        .key("actions")
        .gap(space::S2)
        .center_y()
        .child(dim_if(ui::icon_label_button(p, "copy", &icons::COPY, "Copy"), !busy).on_press(|v: &mut VideoEditor, _: &mut Tx| v.copy()))
        .child(dim_if(ui::icon_label_button(p, "export", &icons::FOLDER, "Export…"), !busy).on_press(|v: &mut VideoEditor, tx: &mut Tx| v.save_as(tx)))
        .child(dim_if(ui::button(p, "save", "Save", true), !busy).on_press(|v: &mut VideoEditor, _: &mut Tx| v.save()));
    row()
        .key("toolbar")
        .h(TOP)
        .px(space::S3)
        .pl(space::S3.max(inset + space::S2))
        .gap(space::S2)
        .center_y()
        .justify_between()
        .fill(p.panel)
        .border(1.0, p.border)
        .child(left)
        .child(actions)
}

fn props(v: &VideoEditor, p: ui::Pal) -> El {
    let mut bar = row().key("props").h(PROPS).px(16.0).gap(space::S3).center_y().fill(p.panel).border(1.0, p.border);
    if v.crop_mode {
        let labels: Vec<&str> = ASPECTS.iter().map(|(l, _)| *l).collect();
        let (_, _, cw, ch) = v.edit.crop_px(v.info.width, v.info.height);
        bar = bar
            .child(text("Shape").font(ui::LABEL).color(p.muted))
            .child(ui::segmented(p, "aspect", &labels, v.aspect, |v: &mut VideoEditor, i, _| v.set_aspect(i)))
            .child(text(format!("{cw} × {ch} px")).font(ui::LABEL).color(p.text))
            .child(el().grow(1.0))
            .child(ui::button(p, "crop-reset", "Reset", false).on_press(|v: &mut VideoEditor, _: &mut Tx| v.reset_crop()))
            .child(ui::button(p, "crop-done", "Done", true).on_press(|v: &mut VideoEditor, _: &mut Tx| v.set_crop_mode(false)));
    } else {
        bar = bar
            .child(icon(&icons::FILM, 16.0).color(p.muted))
            .child(
                text("Drag the yellow handles to trim. Split with S, then cut the part under the playhead with Delete.")
                    .font(ui::LABEL)
                    .color(p.muted),
            );
    }
    bar
}

/// The frame fitted into `w` × `h`: the whole frame with the crop drawn on it in crop mode, the
/// cropped picture otherwise.
fn stage(v: &VideoEditor, p: ui::Pal, w: f32, h: f32) -> El {
    let (fw, fh) = (v.info.width as f32, v.info.height as f32);
    let (cx, cy, cw, ch) = v.edit.crop_px(v.info.width, v.info.height);
    let (sw, sh) = if v.crop_mode { (fw, fh) } else { (cw as f32, ch as f32) };
    let fit = ((w - 48.0) / sw).min((h - 40.0) / sh).clamp(0.01, 2.0);
    let (dw, dh) = ((sw * fit).max(1.0), (sh * fit).max(1.0));

    let picture = |key: &str, ww: f32, hh: f32| match &v.frame {
        Some(px) => el().key(key.to_owned()).size(ww, hh).pixels_fit(px, SurfaceFit::Stretch),
        None => el().key(key.to_owned()).size(ww, hh).fill(Color::BLACK),
    };

    let mut frame = el().key("frame").role("image").label("Video").size(dw, dh).fill(Color::BLACK).shadow(6.0, 24.0, p.shadow);
    if v.crop_mode {
        frame = frame
            .child(picture("picture", dw, dh))
            .cursor(Cursor::Crosshair)
            .drag_threshold(0.0)
            .on_drag(|v: &mut VideoEditor, d: &mut Drag, _: &mut Tx| v.crop_drag(d));
        if let Some(c) = v.edit.crop {
            let k = fit as f64;
            let (x, y, rw, rh) = ((c.x * k) as f32, (c.y * k) as f32, (c.w * k) as f32, (c.h * k) as f32);
            let dim = Color::srgba(0x00_00_00_8C);
            frame = frame
                .child(el().key("dim-t").absolute(0.0, 0.0).size(dw, y.max(0.0)).fill(dim))
                .child(el().key("dim-b").absolute(0.0, y + rh).size(dw, (dh - y - rh).max(0.0)).fill(dim))
                .child(el().key("dim-l").absolute(0.0, y).size(x.max(0.0), rh).fill(dim))
                .child(el().key("dim-r").absolute(x + rw, y).size((dw - x - rw).max(0.0), rh).fill(dim))
                .child(el().key("crop-frame").absolute(x, y).size(rw, rh).border(2.0, Color::WHITE).cursor(Cursor::Grab))
                .child(
                    el().key("crop-size").absolute(x, (y - 26.0).max(2.0)).h(22.0).px(8.0).center().radius(radius::SM)
                        .fill(Color::srgba(0x00_00_00_B0))
                        .child(text(format!("{cw} × {ch}")).font(ui::SMALL).color(Color::WHITE)),
                );
        }
    } else {
        // The whole frame scaled so the crop fills the view, shifted so the crop's corner sits at
        // the view's corner, and clipped.
        frame = frame.clip_rounded(0.0).child(picture("picture", fw * fit, fh * fit).absolute(-(cx as f32) * fit, -(cy as f32) * fit));
        frame = frame.on_press(|v: &mut VideoEditor, _: &mut Tx| v.toggle_play());
    }
    let mut stage = el().key("stage").w(w).h(h).center().fill(if p.dark { Color::srgb(0x0E_0F_12) } else { p.bg }).child(frame);
    if !v.playing && !v.crop_mode && v.frame.is_some() && v.job.is_none() {
        // A big play button over a paused frame.
        stage = stage.child(
            el().key("big-play").absolute(w / 2.0 - 30.0, h / 2.0 - 30.0).size(60.0, 60.0).radius(30.0).center()
                .role("button").label("Play")
                .fill(Color::srgba(0x00_00_00_80)).hover(Color::srgba(0x00_00_00_A8))
                .child(icon(&icons::PLAY, 26.0).color(Color::WHITE))
                .on_press(|v: &mut VideoEditor, _: &mut Tx| v.toggle_play()),
        );
    }
    stage
}

fn panel(v: &VideoEditor, p: ui::Pal, h: f32) -> El {
    let label = |t: &str| text(t).font(ui::LABEL).color(p.muted);
    let format = match v.opts.format {
        Format::Mp4 => 0,
        Format::Gif => 1,
    };
    let quality = VideoQuality::ALL.iter().position(|q| *q == v.opts.quality).unwrap_or(0);
    let q_labels: Vec<&str> = VideoQuality::ALL.iter().map(|q| q.label()).collect();
    let res = Resolution::ALL.iter().position(|r| *r == v.opts.resolution).unwrap_or(0);
    let res_labels: Vec<&str> = Resolution::ALL.iter().map(|r| if *r == Resolution::Original { "Full" } else { r.label() }).collect();
    let fps = FrameRate::ALL.iter().position(|f| *f == v.opts.frame_rate).unwrap_or(0);
    let fps_labels: Vec<&str> = FrameRate::ALL.iter().map(|f| match f { FrameRate::Original => "Same", f => f.label().trim_end_matches(" fps") }).collect();

    let (ow, oh) = snapr_video::output_size(&v.info, &v.edit, &v.opts);
    let ofps = snapr_video::output_fps(&v.info, &v.edit, &v.opts);
    let out_len = v.edit.output_duration();

    let (big, small) = match &v.estimate {
        Estimate::Waiting => ("Estimating…".to_owned(), "Encoding a short sample to measure it".to_owned()),
        Estimate::Bytes(b) => {
            let orig = v.info.file_size.max(1);
            let change = if *b <= orig {
                let pct = ((orig - b) as f64 / orig as f64 * 100.0).round();
                if pct >= 1.0 { format!("{pct}% smaller than the original {}", size_label(orig)) } else { format!("About the same as the original {}", size_label(orig)) }
            } else {
                format!("Larger than the original {}", size_label(orig))
            };
            (format!("≈ {}", size_label(*b)), change)
        }
        Estimate::Failed(e) => ("—".to_owned(), e.clone()),
    };

    col()
        .key("export-panel")
        .w(SIDE)
        .h(h)
        .padding(16.0)
        .gap(10.0)
        .fill(p.panel)
        .border(1.0, p.border)
        .child(text("Export").font(ui::SECTION).color(p.text))
        .child(label("Format"))
        .child(ui::segmented(p, "format", &["MP4", "GIF"], format, |v: &mut VideoEditor, i, _| {
            v.set_opts(|o| o.format = if i == 0 { Format::Mp4 } else { Format::Gif })
        }))
        .child(label("Compression"))
        .child(ui::segmented(p, "quality", &q_labels, quality, |v: &mut VideoEditor, i, _| v.set_opts(|o| o.quality = VideoQuality::ALL[i])))
        .child(label("Resolution"))
        .child(ui::segmented(p, "resolution", &res_labels, res, |v: &mut VideoEditor, i, _| v.set_opts(|o| o.resolution = Resolution::ALL[i])))
        .child(label("Frame rate (fps)"))
        .child(ui::segmented(p, "fps", &fps_labels, fps, |v: &mut VideoEditor, i, _| v.set_opts(|o| o.frame_rate = FrameRate::ALL[i])))
        .child(el().h(4.0))
        .child(
            col().key("estimate").padding(12.0).gap(4.0).radius(radius::MD).fill(p.raised).border(1.0, p.border)
                .child(text("Estimated size").font(ui::SMALL).color(p.muted))
                .child(text(big).font(ui::LARGE).color(p.text))
                .child(text(small).font(ui::SMALL).color(p.muted))
                .child(text(format!("{ow} × {oh} · {ofps} fps · {}", timecode(out_len))).font(ui::SMALL).color(p.muted)),
        )
}

fn transport(v: &VideoEditor, p: ui::Pal) -> El {
    let seg = v.edit.segment_at(v.playhead);
    let part_cut = v.edit.segments.get(seg).is_some_and(|s| !s.keep);
    let out_now = v.edit.to_output(v.playhead);
    let time = match out_now {
        Some(t) => format!("{} / {}", timecode(t), timecode(v.edit.output_duration())),
        None => format!("Cut · {} / {}", timecode(v.playhead), timecode(v.info.duration)),
    };
    let play = el().key("play").role("button").label(if v.playing { "Pause" } else { "Play" }).help("Play or pause (Space)")
        .size(34.0, 34.0).radius(17.0).center()
        .fill(p.accent).hover(p.accent.mix(Color::WHITE, 0.12)).press(p.press)
        .child(icon(if v.playing { &icons::PAUSE } else { &icons::PLAY }, 16.0).color(p.accent_text))
        .on_press(|v: &mut VideoEditor, _: &mut Tx| v.toggle_play());
    let has_cuts = v.edit.segments.len() > 1;
    let mut tools = row().key("edit-tools").gap(space::S2).center_y()
        .child(ui::icon_label_button(p, "mark-in", &icons::MARK_IN, "Start here").help("Trim the start to the playhead (I)").on_press(|v: &mut VideoEditor, _: &mut Tx| v.set_in()))
        .child(ui::icon_label_button(p, "mark-out", &icons::MARK_OUT, "End here").help("Trim the end to the playhead (O)").on_press(|v: &mut VideoEditor, _: &mut Tx| v.set_out()))
        .child(ui::vsep(p))
        .child(ui::icon_label_button(p, "split", &icons::SPLIT, "Split").help("Split at the playhead (S)").on_press(|v: &mut VideoEditor, _: &mut Tx| v.split()))
        .child(dim_if(
            ui::icon_label_button(p, "cut", if part_cut { &icons::RESTORE } else { &icons::SCISSORS }, if part_cut { "Restore part" } else { "Cut part" })
                .help("Cut the part under the playhead, or bring it back (Delete)"),
            has_cuts,
        ).on_press(|v: &mut VideoEditor, _: &mut Tx| v.toggle_part()));
    if has_cuts {
        tools = tools.child(ui::button(p, "clear-cuts", "Remove splits", false).on_press(|v: &mut VideoEditor, _: &mut Tx| v.change(|e| e.clear_cuts())));
    }
    row()
        .key("transport")
        .h(TRANSPORT)
        .px(16.0)
        .gap(space::S3)
        .center_y()
        .fill(p.panel)
        .border(1.0, p.border)
        .child(play)
        .child(text(time).font(ui::MONO).color(p.text))
        .child(el().grow(1.0))
        .child(tools)
}

fn timeline(v: &VideoEditor, p: ui::Pal, w: f32) -> El {
    let tw = (w - 32.0).max(100.0);
    let total = v.info.duration.as_secs_f64().max(1e-9);
    let x = |t: Duration| (t.as_secs_f64() / total) as f32 * tw;

    let mut strip = el().key("strip").w(tw).h(STRIP).radius(radius::MD).clip_rounded(radius::MD).fill(p.raised);
    let cell = tw / THUMBS as f32;
    for (i, t) in v.thumbs.iter().enumerate() {
        let c = el().key(format!("thumb-{i}")).absolute(i as f32 * cell, 0.0).size(cell + 0.5, STRIP);
        strip = strip.child(match t {
            Some(px) => c.pixels_fit(px, SurfaceFit::Fill),
            None => c.fill(p.raised),
        });
    }
    // Cut parts are darkened and struck through.
    for (i, s) in v.edit.segments.iter().enumerate() {
        if !s.keep {
            let (a, b) = (x(s.start), x(s.end));
            strip = strip
                .child(el().key(format!("cut-{i}")).absolute(a, 0.0).size(b - a, STRIP).fill(Color::srgba(0x00_00_00_C0)))
                .child(el().key(format!("cut-line-{i}")).absolute(a, STRIP / 2.0 - 1.0).size(b - a, 2.0).fill(p.danger.alpha(0.8)));
        }
    }
    // Outside the trim is dimmed.
    let (a, b) = (x(v.edit.trim_start), x(v.edit.trim_end));
    let veil = Color::srgba(0x00_00_00_A0);
    strip = strip
        .child(el().key("trim-veil-l").absolute(0.0, 0.0).size(a.max(0.0), STRIP).fill(veil))
        .child(el().key("trim-veil-r").absolute(b, 0.0).size((tw - b).max(0.0), STRIP).fill(veil));
    // Split points.
    for (i, s) in v.edit.segments.iter().enumerate().skip(1) {
        strip = strip.child(el().key(format!("split-{i}")).absolute(x(s.start) - 1.0, 0.0).size(2.0, STRIP).fill(Color::WHITE));
    }
    // The trim frame and its handles.
    let hw = 10.0;
    let grip = |key: &str, at: f32| {
        el().key(key.to_owned()).absolute(at, 0.0).size(hw, STRIP).radius(3.0).fill(trim_color()).center().cursor(Cursor::ResizeEw)
            .child(el().size(2.0, 18.0).radius(1.0).fill(Color::srgba(0x00_00_00_80)))
    };
    strip = strip
        .child(el().key("trim-frame").absolute(a, 0.0).size((b - a).max(2.0), STRIP).border(3.0, trim_color()).radius(4.0))
        .child(grip("trim-in", a.min(tw - hw)))
        .child(grip("trim-out", (b - hw).max(0.0)));
    // Playhead.
    let ph = x(v.playhead).clamp(0.0, tw);
    let head = el().key("playhead").absolute(ph - 1.0, -6.0).size(2.0, STRIP + 12.0).fill(Color::WHITE).shadow(0.0, 3.0, Color::srgba(0x00_00_00_99))
        .child(el().key("playhead-knob").absolute(-5.0, -2.0).size(12.0, 12.0).radius(6.0).fill(Color::WHITE));

    let area = el().key("timeline-area").w(tw).h(STRIP + 12.0).pt(6.0)
        .child(strip)
        .child(head)
        .cursor(Cursor::Default)
        .drag_threshold(0.0)
        .role("slider").label("Timeline")
        .on_drag(|v: &mut VideoEditor, d: &mut Drag, _: &mut Tx| v.timeline_drag(d));

    // Time marks under the strip.
    let mut ruler = el().key("ruler").w(tw).h(16.0);
    let marks = 6;
    for i in 0..=marks {
        let t = v.info.duration.mul_f64(i as f64 / marks as f64);
        let at = (i as f32 / marks as f32 * tw - if i == marks { 40.0 } else if i == 0 { 0.0 } else { 20.0 }).max(0.0);
        ruler = ruler.child(text(timecode(t)).font(ui::SMALL).color(p.faint).absolute(at, 2.0));
    }

    col().key("timeline").h(TIMELINE).px(16.0).pt(8.0).gap(2.0).fill(p.panel).child(area).child(ruler)
}

fn status_bar(v: &VideoEditor, p: ui::Pal) -> El {
    let i = &v.info;
    let kind = match i.format {
        Format::Mp4 => "MP4",
        Format::Gif => "GIF",
    };
    let mut bar = row()
        .key("status")
        .h(STATUS)
        .px(16.0)
        .gap(16.0)
        .center_y()
        .fill(p.panel)
        .border(1.0, p.border)
        .child(text(format!("{} × {} · {:.0} fps · {kind} · {}", i.width, i.height, i.fps, size_label(i.file_size))).font(ui::SMALL).color(p.muted))
        .child(el().grow(1.0));
    if let Some(job) = &v.job {
        let what = match job.target {
            Target::Save(_) => "Exporting",
            Target::Copy(_) => "Preparing to copy",
        };
        let pct = (job.progress.clamp(0.0, 1.0) * 100.0).round();
        bar = bar
            .child(text(format!("{what}… {pct}%")).font(ui::SMALL).color(p.text))
            .child(
                el().key("progress").w(160.0).h(6.0).radius(3.0).fill(p.raised)
                    .child(el().key("progress-fill").w(160.0 * job.progress.clamp(0.0, 1.0)).h(6.0).radius(3.0).fill(p.accent)),
            )
            .child(
                el().key("cancel").role("button").label("Cancel").px(8.0).h(22.0).center().radius(radius::SM).hover(p.hover)
                    .child(text("Cancel").font(ui::SMALL).color(p.accent))
                    .on_press(|v: &mut VideoEditor, _: &mut Tx| v.cancel_job()),
            );
    } else if let Some(s) = &v.status {
        bar = bar.child(text(s.clone()).font(ui::SMALL).color(p.text));
    }
    bar
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> VideoInfo {
        VideoInfo {
            path: PathBuf::from("/nonexistent.mp4"),
            format: Format::Mp4,
            width: 1920,
            height: 1080,
            duration: Duration::from_secs(10),
            frames: 300,
            fps: 30.0,
            file_size: 4_000_000,
        }
    }

    fn editor() -> VideoEditor {
        let mut v = VideoEditor::new(info(), None, VideoQuality::Original);
        v.started = true;
        v
    }

    #[test]
    fn split_cut_and_undo() {
        let mut v = editor();
        v.playhead = Duration::from_secs(4);
        v.toggle_part();
        assert_eq!(v.edit.segments.len(), 1, "nothing to cut before a split");
        v.split();
        v.playhead = Duration::from_secs(6);
        v.split();
        v.playhead = Duration::from_secs(5);
        v.toggle_part();
        assert_eq!(v.edit.output_duration(), Duration::from_secs(8));
        assert_eq!(v.estimate, Estimate::Waiting);
        v.undo();
        assert_eq!(v.edit.output_duration(), Duration::from_secs(10));
        v.redo();
        assert_eq!(v.edit.output_duration(), Duration::from_secs(8));
    }

    #[test]
    fn the_last_part_cannot_be_cut() {
        let mut v = editor();
        v.playhead = Duration::from_secs(5);
        v.split();
        v.playhead = Duration::from_secs(2);
        v.toggle_part();
        v.playhead = Duration::from_secs(7);
        v.toggle_part();
        assert_eq!(v.edit.kept().len(), 1);
    }

    #[test]
    fn in_and_out_points_trim() {
        let mut v = editor();
        v.playhead = Duration::from_secs(2);
        v.set_in();
        v.playhead = Duration::from_secs(7);
        v.set_out();
        assert_eq!(v.edit.output_duration(), Duration::from_secs(5));
        v.set_speed(2.0);
        assert_eq!(v.edit.output_duration(), Duration::from_millis(2500));
    }

    #[test]
    fn aspect_crops_fit_the_frame() {
        let mut v = editor();
        v.set_aspect(3);
        let c = v.edit.crop.unwrap();
        assert_eq!((c.w, c.h), (1080.0, 1080.0));
        assert_eq!(c.x, 420.0);
        let r = new_crop((1800.0, 100.0), (1900.0, 300.0), Some(16.0 / 9.0), (1920.0, 1080.0)).unwrap();
        assert!(r.right() <= 1920.0 + 1e-6 && (r.w / r.h - 16.0 / 9.0).abs() < 1e-6);
        let r = new_crop((500.0, 500.0), (100.0, 300.0), None, (1920.0, 1080.0)).unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (100.0, 300.0, 400.0, 200.0));
    }

    #[test]
    fn labels() {
        assert_eq!(timecode(Duration::from_millis(83_450)), "1:23.4");
        assert_eq!(size_label(4_200_000), "4.2 MB");
        assert_eq!(size_label(820_000), "820 KB");
        assert_eq!(size_label(42_000_000), "42 MB");
    }

    #[test]
    fn half_averages_pixels() {
        let mut img = RgbaImage::new(4, 2);
        img.put_pixel(0, 0, image::Rgba([200, 0, 0, 255]));
        let h = half(&img);
        assert_eq!(h.dimensions(), (2, 1));
        assert_eq!(h.get_pixel(0, 0).0, [50, 0, 0, 64]);
    }
}
