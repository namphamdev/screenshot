//! Frame-accurate reading of MP4 (H.264) and GIF files.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::RgbaImage;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;

use crate::{Format, Result, VideoError};

/// What a video file holds.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    pub path: PathBuf,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub duration: Duration,
    pub frames: usize,
    /// Average frames per second.
    pub fps: f64,
    pub file_size: u64,
}

/// One decoded frame.
pub struct Decoded {
    /// Which frame of the file this is.
    pub index: usize,
    /// When it is shown.
    pub at: Duration,
    pub image: RgbaImage,
}

/// A decoder, each frame's start time, the end time and the picture size.
type Opened<D> = (D, Vec<Duration>, Duration, (u32, u32));

/// Reads a video frame by frame, and seeks to any frame. Reading forward is cheap; seeking
/// back in an MP4 decodes again from the key frame before the target.
pub struct VideoReader {
    info: VideoInfo,
    times: Vec<Duration>,
    inner: Inner,
}

enum Inner {
    Mp4(Box<Mp4Dec>),
    Gif(Box<GifDec>),
}

fn open_err(e: impl std::fmt::Display) -> VideoError { VideoError::Open(e.to_string()) }
fn dec_err(e: impl std::fmt::Display) -> VideoError { VideoError::Decode(e.to_string()) }

impl VideoReader {
    /// Opens an `.mp4` or `.gif` file. The format comes from the file's first bytes, not its
    /// name.
    pub fn open(path: &Path) -> Result<VideoReader> {
        let file_size = std::fs::metadata(path)?.len();
        let mut head = [0u8; 12];
        {
            use std::io::Read;
            let mut f = File::open(path)?;
            let n = f.read(&mut head)?;
            if n < 6 {
                return Err(open_err("the file is too short"));
            }
        }
        if head.starts_with(b"GIF8") {
            let (dec, times, end, (w, h)) = GifDec::open(path)?;
            Ok(Self::assemble(path, Format::Gif, w, h, file_size, times, Inner::Gif(Box::new(dec)), Some(end)))
        } else if &head[4..8] == b"ftyp" {
            let (dec, times, end, (w, h)) = Mp4Dec::open(path, file_size)?;
            Ok(Self::assemble(path, Format::Mp4, w, h, file_size, times, Inner::Mp4(Box::new(dec)), Some(end)))
        } else {
            Err(open_err("only MP4 and GIF files can be edited"))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        path: &Path,
        format: Format,
        width: u32,
        height: u32,
        file_size: u64,
        times: Vec<Duration>,
        inner: Inner,
        end: Option<Duration>,
    ) -> VideoReader {
        let frames = times.len();
        let duration = end.unwrap_or_else(|| times.last().copied().unwrap_or_default());
        let fps = if duration.is_zero() { 0.0 } else { frames as f64 / duration.as_secs_f64() };
        VideoReader {
            info: VideoInfo { path: path.to_path_buf(), format, width, height, duration, frames, fps, file_size },
            times,
            inner,
        }
    }

    pub fn info(&self) -> &VideoInfo { &self.info }

    /// When each frame is shown.
    pub fn times(&self) -> &[Duration] { &self.times }

    /// The frame on screen at `t`: the last one that starts at or before it.
    pub fn index_at(&self, t: Duration) -> usize {
        match self.times.binary_search(&t) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => (i - 1).min(self.times.len().saturating_sub(1)),
        }
    }

    /// Makes `index` the next frame [`read`](Self::read) returns.
    pub fn seek(&mut self, index: usize) -> Result<()> {
        let index = index.min(self.times.len());
        match &mut self.inner {
            Inner::Mp4(d) => d.seek(index),
            Inner::Gif(d) => d.seek(index),
        }
    }

    /// The next frame, or `None` at the end.
    pub fn read(&mut self) -> Result<Option<Decoded>> {
        let times = &self.times;
        match &mut self.inner {
            Inner::Mp4(d) => d.read(times),
            Inner::Gif(d) => d.read(times),
        }
    }

    /// The frame on screen at `t`.
    pub fn frame_at(&mut self, t: Duration) -> Result<Decoded> {
        let i = self.index_at(t);
        self.seek(i)?;
        self.read()?.ok_or_else(|| dec_err("no frame at that time"))
    }

    /// The index of the next frame `read` returns.
    pub fn position(&self) -> usize {
        match &self.inner {
            Inner::Mp4(d) => d.next,
            Inner::Gif(d) => d.next,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// MP4

struct Mp4Dec {
    reader: mp4::Mp4Reader<BufReader<File>>,
    track: u32,
    decoder: Decoder,
    /// SPS and PPS with start codes, fed before every key frame.
    headers: Vec<u8>,
    /// Bytes in each NAL length prefix.
    nal_len: usize,
    keys: Vec<bool>,
    width: u32,
    height: u32,
    /// Next sample (0-based) `read` returns.
    next: usize,
    /// Last sample fed to the decoder.
    fed: Option<usize>,
    rgba: Vec<u8>,
}

impl Mp4Dec {
    fn open(path: &Path, size: u64) -> Result<Opened<Mp4Dec>> {
        let reader = mp4::Mp4Reader::read_header(BufReader::new(File::open(path)?), size).map_err(open_err)?;
        let track = reader
            .tracks()
            .values()
            .find(|t| matches!(t.media_type(), Ok(mp4::MediaType::H264)))
            .ok_or_else(|| open_err("the file has no H.264 video"))?;
        let id = track.track_id();
        let (width, height) = (track.width() as u32, track.height() as u32);
        if width < 2 || height < 2 {
            return Err(open_err("the video has no picture size"));
        }
        let scale = track.timescale().max(1) as f64;
        let sps = track.sequence_parameter_set().map_err(open_err)?.to_vec();
        let pps = track.picture_parameter_set().map_err(open_err)?.to_vec();
        let stbl = &track.trak.mdia.minf.stbl;
        let nal_len = stbl.stsd.avc1.as_ref().map(|a| (a.avcc.length_size_minus_one & 3) as usize + 1).unwrap_or(4);
        let count = track.sample_count() as usize;
        if count == 0 {
            return Err(open_err("the video has no frames"));
        }
        let mut times = Vec::with_capacity(count);
        let mut ticks = 0u64;
        let mut last_delta = 0u64;
        for e in &stbl.stts.entries {
            for _ in 0..e.sample_count {
                if times.len() == count {
                    break;
                }
                times.push(Duration::from_secs_f64(ticks as f64 / scale));
                ticks += e.sample_delta as u64;
                last_delta = e.sample_delta as u64;
            }
        }
        while times.len() < count {
            times.push(Duration::from_secs_f64(ticks as f64 / scale));
            ticks += last_delta;
        }
        let end = Duration::from_secs_f64(ticks as f64 / scale);
        let mut keys = vec![stbl.stss.is_none(); count];
        if let Some(stss) = &stbl.stss {
            for &n in &stss.entries {
                if let Some(k) = keys.get_mut((n as usize).wrapping_sub(1)) {
                    *k = true;
                }
            }
        }
        keys[0] = true;
        let mut headers = Vec::new();
        for nal in [&sps, &pps] {
            headers.extend_from_slice(&[0, 0, 0, 1]);
            headers.extend_from_slice(nal);
        }
        let decoder = Decoder::new().map_err(open_err)?;
        let dec = Mp4Dec { reader, track: id, decoder, headers, nal_len, keys, width, height, next: 0, fed: None, rgba: Vec::new() };
        Ok((dec, times, end, (width, height)))
    }

    fn seek(&mut self, index: usize) -> Result<()> {
        self.next = index;
        Ok(())
    }

    /// Feeds sample `i` to the decoder, and returns the picture when `keep`.
    fn feed(&mut self, i: usize, keep: bool) -> Result<Option<RgbaImage>> {
        let sample = self
            .reader
            .read_sample(self.track, i as u32 + 1)
            .map_err(dec_err)?
            .ok_or_else(|| dec_err("a frame is missing from the file"))?;
        let mut annexb = Vec::with_capacity(sample.bytes.len() + self.headers.len() + 16);
        if self.keys[i] {
            annexb.extend_from_slice(&self.headers);
        }
        let data = &sample.bytes[..];
        let mut at = 0;
        while at + self.nal_len <= data.len() {
            let mut len = 0usize;
            for b in &data[at..at + self.nal_len] {
                len = (len << 8) | *b as usize;
            }
            at += self.nal_len;
            let end = (at + len).min(data.len());
            annexb.extend_from_slice(&[0, 0, 0, 1]);
            annexb.extend_from_slice(&data[at..end]);
            at = end;
        }
        self.fed = Some(i);
        let decoded = self.decoder.decode(&annexb).map_err(dec_err)?;
        if !keep {
            return Ok(None);
        }
        let Some(yuv) = decoded else { return Ok(None) };
        let (w, h) = yuv.dimensions();
        self.rgba.resize(w * h * 4, 0);
        yuv.write_rgba8(&mut self.rgba);
        let img = RgbaImage::from_raw(w as u32, h as u32, self.rgba.clone()).ok_or_else(|| dec_err("bad frame size"))?;
        Ok(Some(img))
    }

    fn read(&mut self, times: &[Duration]) -> Result<Option<Decoded>> {
        let i = self.next;
        if i >= times.len() {
            return Ok(None);
        }
        // Continue from where the decoder is when that's on the way; otherwise start again at
        // the key frame before the target.
        let key = (0..=i).rev().find(|&k| self.keys[k]).unwrap_or(0);
        let from = match self.fed {
            Some(f) if f < i && f + 1 >= key => f + 1,
            _ => {
                self.decoder = Decoder::new().map_err(dec_err)?;
                key
            }
        };
        for j in from..i {
            self.feed(j, false)?;
        }
        let image = match self.feed(i, true)? {
            Some(img) => img,
            // OpenH264 returned no picture; show a blank frame rather than stopping playback.
            None => RgbaImage::from_pixel(self.width, self.height, image::Rgba([0, 0, 0, 255])),
        };
        self.next = i + 1;
        Ok(Some(Decoded { index: i, at: times[i], image }))
    }
}

// ---------------------------------------------------------------------------------------------
// GIF

struct GifDec {
    path: PathBuf,
    decoder: Option<gif::Decoder<BufReader<File>>>,
    canvas: RgbaImage,
    /// What the canvas looked like before the last frame, for `Dispose::Previous`.
    restore: Option<RgbaImage>,
    /// How to clear the last frame before drawing the next.
    dispose: Option<(gif::DisposalMethod, u32, u32, u32, u32)>,
    /// Index of the next frame the decoder yields.
    decoded: usize,
    /// Next frame `read` returns.
    next: usize,
}

fn gif_decoder(path: &Path) -> Result<gif::Decoder<BufReader<File>>> {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    opts.read_info(BufReader::new(File::open(path)?)).map_err(open_err)
}

/// GIF delays are in hundredths of a second; browsers show 0 and 1 as 0.1 s.
fn gif_delay(cs: u16) -> Duration { Duration::from_millis(if cs < 2 { 100 } else { cs as u64 * 10 }) }

impl GifDec {
    fn open(path: &Path) -> Result<Opened<GifDec>> {
        let mut d = gif_decoder(path)?;
        let (w, h) = (d.width() as u32, d.height() as u32);
        if w == 0 || h == 0 {
            return Err(open_err("the GIF has no picture size"));
        }
        let mut times = Vec::new();
        let mut t = Duration::ZERO;
        while let Some(frame) = d.next_frame_info().map_err(open_err)? {
            times.push(t);
            t += gif_delay(frame.delay);
            // Skip the pixels; only the timing is needed here.
            let mut sink = vec![0u8; d.buffer_size()];
            d.read_into_buffer(&mut sink).map_err(open_err)?;
        }
        if times.is_empty() {
            return Err(open_err("the GIF has no frames"));
        }
        let dec = GifDec {
            path: path.to_path_buf(),
            decoder: None,
            canvas: RgbaImage::new(w, h),
            restore: None,
            dispose: None,
            decoded: 0,
            next: 0,
        };
        Ok((dec, times, t, (w, h)))
    }

    fn seek(&mut self, index: usize) -> Result<()> {
        self.next = index;
        Ok(())
    }

    fn rewind(&mut self) -> Result<()> {
        self.decoder = Some(gif_decoder(&self.path)?);
        self.canvas = RgbaImage::new(self.canvas.width(), self.canvas.height());
        self.restore = None;
        self.dispose = None;
        self.decoded = 0;
        Ok(())
    }

    /// Draws the next frame onto the canvas.
    fn step(&mut self) -> Result<bool> {
        if self.decoder.is_none() {
            self.rewind()?;
        }
        if let Some((method, x, y, w, h)) = self.dispose.take() {
            match method {
                gif::DisposalMethod::Background => {
                    for yy in y..(y + h).min(self.canvas.height()) {
                        for xx in x..(x + w).min(self.canvas.width()) {
                            self.canvas.put_pixel(xx, yy, image::Rgba([0, 0, 0, 0]));
                        }
                    }
                }
                gif::DisposalMethod::Previous => {
                    if let Some(prev) = self.restore.take() {
                        self.canvas = prev;
                    }
                }
                _ => {}
            }
        }
        let d = self.decoder.as_mut().ok_or_else(|| dec_err("decoder gone"))?;
        let Some(frame) = d.read_next_frame().map_err(dec_err)? else { return Ok(false) };
        let (fx, fy, fw, fh) = (frame.left as u32, frame.top as u32, frame.width as u32, frame.height as u32);
        if frame.dispose == gif::DisposalMethod::Previous {
            self.restore = Some(self.canvas.clone());
        }
        let buf = &frame.buffer;
        for yy in 0..fh {
            for xx in 0..fw {
                let (cx, cy) = (fx + xx, fy + yy);
                if cx >= self.canvas.width() || cy >= self.canvas.height() {
                    continue;
                }
                let o = ((yy * fw + xx) * 4) as usize;
                if o + 3 < buf.len() && buf[o + 3] != 0 {
                    self.canvas.put_pixel(cx, cy, image::Rgba([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]));
                }
            }
        }
        self.dispose = Some((frame.dispose, fx, fy, fw, fh));
        self.decoded += 1;
        Ok(true)
    }

    fn read(&mut self, times: &[Duration]) -> Result<Option<Decoded>> {
        let i = self.next;
        if i >= times.len() {
            return Ok(None);
        }
        if self.decoded > i + 1 || self.decoder.is_none() {
            self.rewind()?;
        }
        while self.decoded < i + 1 {
            if !self.step()? {
                return Ok(None);
            }
        }
        self.next = i + 1;
        let mut image = self.canvas.clone();
        // Show transparent pixels on black, like the MP4 path.
        for p in image.pixels_mut() {
            if p.0[3] < 255 {
                let a = p.0[3] as u16;
                for c in 0..3 {
                    p.0[c] = ((p.0[c] as u16 * a) / 255) as u8;
                }
                p.0[3] = 255;
            }
        }
        Ok(Some(Decoded { index: i, at: times[i], image }))
    }
}
