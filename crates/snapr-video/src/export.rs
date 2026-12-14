//! Rendering an [`Edit`] to a new MP4 or GIF, and estimating how big that file will be.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use image::RgbaImage;
use snapr_record::{Encoder, Frame, GifEncoder, Mp4Encoder, Quality};

use crate::{Edit, Format, Result, VideoError, VideoInfo, VideoQuality, VideoReader};

/// Output size, by the length of the picture's shorter side. Never scales up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Resolution {
    #[default]
    Original,
    P1080,
    P720,
    P480,
    P360,
}

impl Resolution {
    pub const ALL: [Resolution; 5] = [Resolution::Original, Resolution::P1080, Resolution::P720, Resolution::P480, Resolution::P360];
    pub fn label(self) -> &'static str {
        match self {
            Resolution::Original => "Original",
            Resolution::P1080 => "1080p",
            Resolution::P720 => "720p",
            Resolution::P480 => "480p",
            Resolution::P360 => "360p",
        }
    }
    fn short_side(self) -> Option<u32> {
        match self {
            Resolution::Original => None,
            Resolution::P1080 => Some(1080),
            Resolution::P720 => Some(720),
            Resolution::P480 => Some(480),
            Resolution::P360 => Some(360),
        }
    }
}

/// Output frame rate. Never higher than the source plays at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FrameRate {
    #[default]
    Original,
    Fps60,
    Fps30,
    Fps24,
    Fps15,
    Fps10,
}

impl FrameRate {
    pub const ALL: [FrameRate; 6] = [FrameRate::Original, FrameRate::Fps60, FrameRate::Fps30, FrameRate::Fps24, FrameRate::Fps15, FrameRate::Fps10];
    pub fn label(self) -> &'static str {
        match self {
            FrameRate::Original => "Original",
            FrameRate::Fps60 => "60 fps",
            FrameRate::Fps30 => "30 fps",
            FrameRate::Fps24 => "24 fps",
            FrameRate::Fps15 => "15 fps",
            FrameRate::Fps10 => "10 fps",
        }
    }
    pub fn fps(self) -> Option<u32> {
        match self {
            FrameRate::Original => None,
            FrameRate::Fps60 => Some(60),
            FrameRate::Fps30 => Some(30),
            FrameRate::Fps24 => Some(24),
            FrameRate::Fps15 => Some(15),
            FrameRate::Fps10 => Some(10),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    pub format: Format,
    pub quality: VideoQuality,
    pub resolution: Resolution,
    pub frame_rate: FrameRate,
}

impl ExportOptions {
    /// Keep everything as it is.
    pub fn original(format: Format) -> Self {
        ExportOptions { format, quality: VideoQuality::Original, resolution: Resolution::Original, frame_rate: FrameRate::Original }
    }
}

#[derive(Clone, Debug)]
pub struct ExportResult {
    pub path: PathBuf,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub duration: Duration,
    pub frames: u32,
    /// The file was copied as it was, without re-encoding.
    pub copied: bool,
    /// The first frame, for thumbnails.
    pub poster: Option<RgbaImage>,
}

/// Reports progress from 0 to 1.
pub type Progress<'a> = &'a mut dyn FnMut(f32);

/// GIFs can't show more than 50 frames a second and rarely need 30.
const GIF_MAX_FPS: u32 = 30;

/// Width and height of the exported picture.
pub fn output_size(info: &VideoInfo, edit: &Edit, opts: &ExportOptions) -> (u32, u32) {
    let (_, _, w, h) = edit.crop_px(info.width, info.height);
    let (w, h) = match opts.resolution.short_side() {
        Some(side) if w.min(h) > side => {
            let k = side as f64 / w.min(h) as f64;
            ((w as f64 * k).round() as u32, (h as f64 * k).round() as u32)
        }
        _ => (w, h),
    };
    match opts.format {
        Format::Mp4 => ((w & !1).max(2), (h & !1).max(2)),
        Format::Gif => (w.max(1), h.max(1)),
    }
}

/// Frames per second of the output.
pub fn output_fps(info: &VideoInfo, edit: &Edit, opts: &ExportOptions) -> u32 {
    let source = (info.fps * edit.speed as f64).round().max(1.0) as u32;
    let cap = match opts.format {
        Format::Mp4 => 60,
        Format::Gif => GIF_MAX_FPS,
    };
    opts.frame_rate.fps().unwrap_or(source).min(source).min(cap).max(1)
}

/// True when the source can be copied as it is.
fn is_plain_copy(info: &VideoInfo, edit: &Edit, opts: &ExportOptions) -> bool {
    edit.is_identity()
        && opts.format == info.format
        && opts.quality == VideoQuality::Original
        && output_size(info, edit, opts) == (info.width, info.height)
        && opts.frame_rate.fps().is_none_or(|f| f as f64 >= info.fps - 0.5)
}

/// Renders the edit to `out`. Copies the file when nothing changes.
pub fn export(
    src: &Path,
    edit: &Edit,
    opts: &ExportOptions,
    out: &Path,
    progress: Progress,
    cancel: &AtomicBool,
) -> Result<ExportResult> {
    let mut reader = VideoReader::open(src)?;
    let info = reader.info().clone();
    if is_plain_copy(&info, edit, opts) {
        std::fs::copy(src, out)?;
        progress(1.0);
        let poster = reader.frame_at(Duration::ZERO).ok().map(|d| d.image);
        return Ok(ExportResult {
            path: out.to_path_buf(),
            bytes: std::fs::metadata(out)?.len(),
            width: info.width,
            height: info.height,
            duration: info.duration,
            frames: info.frames as u32,
            copied: true,
            poster,
        });
    }
    let total = edit.output_duration();
    let result = render(&mut reader, edit, opts, out, None, &mut |t| progress((t.as_secs_f64() / total.as_secs_f64().max(1e-6)) as f32), cancel);
    if result.is_err() {
        let _ = std::fs::remove_file(out);
    }
    let r = result?;
    progress(1.0);
    Ok(ExportResult { path: out.to_path_buf(), bytes: std::fs::metadata(out)?.len(), copied: false, ..r })
}

/// About how many bytes [`export`] would write. Encodes a few seconds from the middle of the
/// output and scales up, so it takes a moment; run it off the UI thread.
pub fn estimate(src: &Path, edit: &Edit, opts: &ExportOptions, cancel: &AtomicBool) -> Result<u64> {
    let mut reader = VideoReader::open(src)?;
    let info = reader.info().clone();
    if is_plain_copy(&info, edit, opts) {
        return Ok(info.file_size);
    }
    let total = edit.output_duration();
    if total.is_zero() {
        return Err(VideoError::Empty);
    }
    // One H.264 key-frame interval is 4 s, so a 4 s sample weighs key frames fairly.
    let sample = match opts.format {
        Format::Mp4 => Duration::from_secs(4),
        Format::Gif => Duration::from_secs(3),
    }
    .min(total);
    let start = (total - sample) / 2;
    static RUN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let run = RUN.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("snapr-estimate-{}-{run}.{}", std::process::id(), opts.format.extension()));
    let r = render(&mut reader, edit, opts, &tmp, Some((start, start + sample)), &mut |_| {}, cancel);
    let bytes = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    let _ = std::fs::remove_file(&tmp);
    r?;
    if sample >= total {
        return Ok(bytes);
    }
    Ok((bytes as f64 * total.as_secs_f64() / sample.as_secs_f64()) as u64)
}

/// Decodes the kept parts, crops, scales and retimes them, and encodes to `out`. `window`
/// limits the work to that stretch of output time (for estimates).
fn render(
    reader: &mut VideoReader,
    edit: &Edit,
    opts: &ExportOptions,
    out: &Path,
    window: Option<(Duration, Duration)>,
    progress: &mut dyn FnMut(Duration),
    cancel: &AtomicBool,
) -> Result<ExportResult> {
    let info = reader.info().clone();
    let kept = edit.kept();
    if kept.is_empty() {
        return Err(VideoError::Empty);
    }
    let (cx, cy, cw, ch) = edit.crop_px(info.width, info.height);
    let (ow, oh) = output_size(&info, edit, opts);
    let fps = output_fps(&info, edit, opts);
    let quality = Quality::for_level(opts.quality);
    let mut encoder: Box<dyn Encoder> = match opts.format {
        Format::Mp4 => Box::new(Mp4Encoder::with_quality(out, ow, oh, fps, quality)?),
        Format::Gif => Box::new(GifEncoder::with_quality(out, ow, oh, fps, ow, quality)?),
    };
    let speed = (edit.speed as f64).clamp(0.1, 16.0);
    let step = Duration::from_secs_f64(1.0 / fps as f64);
    // A frame due within a tenth of a step of its slot counts as on time, so 30 fps sources
    // with slightly uneven timestamps keep all their frames at 30 fps.
    let slack = step / 10;
    let mut next_emit = Duration::ZERO;
    let mut acc = Duration::ZERO;
    let mut frames = 0u32;
    let mut poster = None;
    let mut last_out = Duration::ZERO;
    let times: Vec<Duration> = reader.times().to_vec();

    'ranges: for (a, b) in kept {
        let range_out = (b - a).div_f64(speed);
        if let Some((ws, we)) = window
            && (acc + range_out <= ws || acc >= we)
        {
            acc += range_out;
            continue;
        }
        // In a window, start reading near the window instead of at the range start.
        let read_from = match window {
            Some((ws, _)) if ws > acc => a + (ws - acc).mul_f64(speed),
            _ => a,
        };
        reader.seek(reader.index_at(read_from))?;
        while let Some(f) = reader.read()? {
            if cancel.load(Ordering::Relaxed) {
                return Err(VideoError::Cancelled);
            }
            if f.at >= b {
                break;
            }
            let shown_until = times.get(f.index + 1).copied().unwrap_or(info.duration);
            if shown_until <= a {
                continue;
            }
            let ot = acc + (f.at.max(a) - a).div_f64(speed);
            let ot = match window {
                Some((ws, we)) => {
                    if ot >= we {
                        break 'ranges;
                    }
                    if ot + step <= ws {
                        continue;
                    }
                    ot.saturating_sub(ws)
                }
                None => ot,
            };
            if frames > 0 && ot + slack < next_emit {
                continue;
            }
            let img = if (cx, cy, cw, ch) == (0, 0, info.width, info.height) {
                f.image
            } else {
                image::imageops::crop_imm(&f.image, cx, cy, cw, ch).to_image()
            };
            let img = if img.dimensions() == (ow, oh) {
                img
            } else {
                image::imageops::resize(&img, ow, oh, image::imageops::FilterType::Triangle)
            };
            if poster.is_none() {
                poster = Some(img.clone());
            }
            encoder.push(&Frame { image: Arc::new(img), at: ot })?;
            frames += 1;
            last_out = ot;
            next_emit = ot.max(next_emit) + step;
            progress(ot);
        }
        acc += range_out;
    }
    if frames == 0 {
        return Err(VideoError::Empty);
    }
    encoder.finish()?;
    Ok(ExportResult {
        path: out.to_path_buf(),
        bytes: 0,
        width: ow,
        height: oh,
        duration: last_out + step,
        frames,
        copied: false,
        poster,
    })
}
