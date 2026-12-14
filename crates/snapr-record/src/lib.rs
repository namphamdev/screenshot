//! Screen recording.
//!
//! Frames come from the platform recorder (`xcap`, which uses
//! ScreenCaptureKit on macOS and Desktop Duplication / Windows Graphics
//! Capture on Windows) and are encoded on a worker thread, either to an
//! H.264 MP4 (OpenH264 + an MP4 muxer) or to an animated GIF (NeuQuant
//! palette per frame).
//!
//! Audio is not recorded yet.

mod gif_enc;
mod mp4_enc;
mod source;

pub use gif_enc::GifEncoder;
pub use mp4_enc::Mp4Encoder;
pub use snapr_core::VideoQuality;

use image::RgbaImage;
use snapr_core::Rect;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("no display contains the recording area")]
    NoDisplay,
    #[error("the recording area is too small")]
    TooSmall,
    #[error("recording failed: {0}")]
    Source(String),
    #[error("encoding failed: {0}")]
    Encode(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, RecordError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Mp4,
    Gif,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Mp4 => "mp4",
            Format::Gif => "gif",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Area to record, in native global coordinates.
    pub rect: Rect,
    pub format: Format,
    pub fps: u32,
    pub show_cursor: bool,
    /// GIFs wider than this are scaled down.
    pub gif_max_width: u32,
    pub out: PathBuf,
}

/// One encoded frame's pixels and when it was taken.
pub struct Frame {
    pub image: std::sync::Arc<RgbaImage>,
    pub at: Duration,
}

/// What a finished recording produced.
#[derive(Clone, Debug)]
pub struct Output {
    pub path: PathBuf,
    pub format: Format,
    pub duration: Duration,
    pub frames: u32,
    /// The first frame, for thumbnails.
    pub poster: RgbaImage,
}

/// Takes frames in time order and writes a file.
pub trait Encoder: Send {
    fn push(&mut self, frame: &Frame) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

/// Encoder settings that trade file size for quality.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// H.264 bits per pixel per frame.
    pub bits_per_pixel: f64,
    /// The H.264 bitrate never goes below this, in bits per second.
    pub min_bitrate: u32,
    /// GIF palette size, 2 to 256.
    pub gif_colors: u16,
    /// NeuQuant sampling factor, 1 (best) to 30 (fastest).
    pub gif_sample: i32,
}

impl Quality {
    /// What the recorder uses. Screen content is high detail and mostly static: roughly 0.12
    /// bits per pixel per frame keeps text sharp at a sane file size.
    pub const RECORDING: Quality = Quality { bits_per_pixel: 0.12, min_bitrate: 1_500_000, gif_colors: 256, gif_sample: 10 };

    /// The encoder settings for a compression level. `Original` re-encodes like the recorder.
    pub fn for_level(level: snapr_core::VideoQuality) -> Quality {
        use snapr_core::VideoQuality as Q;
        match level {
            Q::Original | Q::High => Quality::RECORDING,
            Q::Medium => Quality { bits_per_pixel: 0.06, min_bitrate: 600_000, gif_colors: 128, gif_sample: 10 },
            Q::Low => Quality { bits_per_pixel: 0.028, min_bitrate: 250_000, gif_colors: 48, gif_sample: 15 },
        }
    }

    /// The H.264 target bitrate for a frame size and rate, in bits per second.
    pub fn bitrate(&self, width: u32, height: u32, fps: u32) -> u32 {
        let bps = width as f64 * height as f64 * fps.max(1) as f64 * self.bits_per_pixel;
        bps.clamp(self.min_bitrate as f64, 40e6) as u32
    }
}

struct Shared {
    paused: AtomicBool,
    stop: AtomicBool,
    paused_total: Mutex<(Duration, Option<Instant>)>,
    error: Mutex<Option<String>>,
}

/// A running recording.
pub struct Recorder {
    shared: Arc<Shared>,
    started: Instant,
    source: Option<source::Source>,
    worker: Option<JoinHandle<Result<(u32, Option<RgbaImage>, Duration)>>>,
    options: Options,
}

impl Recorder {
    pub fn start(options: Options) -> Result<Recorder> {
        if options.rect.w < 16.0 || options.rect.h < 16.0 {
            return Err(RecordError::TooSmall);
        }
        let fps = options.fps.clamp(1, 60);
        let (tx, rx) = mpsc::sync_channel::<Frame>(4);
        let shared = Arc::new(Shared {
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            paused_total: Mutex::new((Duration::ZERO, None)),
            error: Mutex::new(None),
        });
        let source = source::Source::start(options.rect, fps, options.show_cursor, tx, shared.clone())?;
        let worker_opts = options.clone();
        let worker_shared = shared.clone();
        let worker = std::thread::Builder::new()
            .name("snapr-encode".into())
            .spawn(move || encode_loop(rx, worker_opts, fps, worker_shared))?;
        Ok(Recorder {
            shared,
            started: Instant::now(),
            source: Some(source),
            worker: Some(worker),
            options,
        })
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Time recorded so far, not counting pauses.
    pub fn elapsed(&self) -> Duration {
        let paused = self.shared.paused_total.lock().map(|g| {
            g.0 + g.1.map(|at| at.elapsed()).unwrap_or_default()
        });
        self.started.elapsed().saturating_sub(paused.unwrap_or_default())
    }

    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, paused: bool) {
        if self.shared.paused.swap(paused, Ordering::SeqCst) == paused {
            return;
        }
        if let Ok(mut g) = self.shared.paused_total.lock() {
            if paused {
                g.1 = Some(Instant::now());
            } else if let Some(at) = g.1.take() {
                g.0 += at.elapsed();
            }
        }
    }

    /// The first error the capture or encoder hit, if any.
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().ok().and_then(|e| e.clone())
    }

    /// Stop and finish the file.
    pub fn stop(self) -> Result<Output> {
        self.end_capture().finish()
    }

    /// Stop and delete the file.
    pub fn cancel(self) {
        self.end_capture().discard();
    }

    /// Stops capturing now and hands back the rest of the work. On macOS the
    /// capture stream can't leave the thread that started it, but the
    /// returned [`Finishing`] can, so the slow encoder flush can run on a
    /// background thread.
    pub fn end_capture(mut self) -> Finishing {
        self.stop_source();
        Finishing { worker: self.worker.take(), options: self.options.clone() }
    }

    fn stop_source(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(source) = self.source.take() {
            source.stop();
        }
    }
}

/// A recording whose capture has stopped while the encoder finishes the file.
pub struct Finishing {
    worker: Option<JoinHandle<Result<(u32, Option<RgbaImage>, Duration)>>>,
    options: Options,
}

impl Finishing {
    /// Wait for the encoder and return the finished file.
    pub fn finish(mut self) -> Result<Output> {
        let worker = self.worker.take().ok_or_else(|| RecordError::Encode("already stopped".into()))?;
        let (frames, poster, duration) = worker
            .join()
            .map_err(|_| RecordError::Encode("encoder thread panicked".into()))??;
        let poster = poster.ok_or_else(|| RecordError::Source("no frames were captured".into()))?;
        Ok(Output {
            path: self.options.out.clone(),
            format: self.options.format,
            duration,
            frames,
            poster,
        })
    }

    /// Wait for the encoder, then delete the file.
    pub fn discard(self) {
        let path = self.options.out.clone();
        let _ = self.finish();
        let _ = std::fs::remove_file(path);
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop_source();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn encode_loop(
    rx: mpsc::Receiver<Frame>,
    options: Options,
    fps: u32,
    shared: Arc<Shared>,
) -> Result<(u32, Option<RgbaImage>, Duration)> {
    let mut encoder: Option<Box<dyn Encoder>> = None;
    let mut poster = None;
    let mut frames = 0u32;
    let mut last = Duration::ZERO;
    let result: Result<()> = (|| {
        for frame in rx.iter() {
            if encoder.is_none() {
                let (w, h) = frame.image.dimensions();
                encoder = Some(match options.format {
                    Format::Mp4 => Box::new(Mp4Encoder::create(&options.out, w, h, fps)?),
                    Format::Gif => Box::new(GifEncoder::create(&options.out, w, h, fps, options.gif_max_width)?),
                });
                poster = Some((*frame.image).clone());
            }
            if let Some(enc) = encoder.as_mut() {
                enc.push(&frame)?;
            }
            frames += 1;
            last = frame.at;
        }
        if let Some(enc) = encoder.take() {
            enc.finish()?;
        }
        Ok(())
    })();
    if let Err(e) = &result {
        if let Ok(mut slot) = shared.error.lock() {
            slot.get_or_insert_with(|| e.to_string());
        }
        shared.stop.store(true, Ordering::SeqCst);
    }
    result.map(|_| (frames, poster, last))
}

/// Make the frame size even (H.264 4:2:0 needs it) by trimming a pixel.
pub(crate) fn even(img: RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (ew, eh) = (w & !1, h & !1);
    if (ew, eh) == (w, h) {
        img
    } else {
        image::imageops::crop_imm(&img, 0, 0, ew.max(2), eh.max(2)).to_image()
    }
}

#[cfg(test)]
mod tests;
