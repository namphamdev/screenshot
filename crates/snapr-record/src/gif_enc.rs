//! Animated GIF with a NeuQuant palette per frame.

use crate::{Encoder, Frame, Quality, RecordError, Result};
use image::RgbaImage;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

pub struct GifEncoder {
    enc: gif::Encoder<BufWriter<File>>,
    width: u32,
    height: u32,
    last_at_cs: u64,
    pending: Option<(u64, RgbaImage)>,
    frame_cs: u16,
    colors: usize,
    sample: i32,
}

fn err(e: impl std::fmt::Display) -> RecordError {
    RecordError::Encode(e.to_string())
}

impl GifEncoder {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32, max_width: u32) -> Result<Self> {
        Self::with_quality(path, width, height, fps, max_width, Quality::RECORDING)
    }

    /// Like [`GifEncoder::create`], with the palette size taken from `quality`.
    pub fn with_quality(path: &Path, width: u32, height: u32, fps: u32, max_width: u32, quality: Quality) -> Result<Self> {
        let max_width = max_width.max(64);
        let (w, h) = if width > max_width {
            (max_width, ((height as f64 * max_width as f64 / width as f64).round() as u32).max(1))
        } else {
            (width, height)
        };
        let (w, h) = (w.min(u16::MAX as u32), h.min(u16::MAX as u32));
        let file = BufWriter::new(File::create(path)?);
        let mut enc = gif::Encoder::new(file, w as u16, h as u16, &[]).map_err(err)?;
        enc.set_repeat(gif::Repeat::Infinite).map_err(err)?;
        Ok(GifEncoder {
            enc,
            width: w,
            height: h,
            last_at_cs: 0,
            pending: None,
            frame_cs: (100 / fps.max(1)).max(2) as u16,
            colors: quality.gif_colors.clamp(2, 256) as usize,
            sample: quality.gif_sample.clamp(1, 30),
        })
    }

    fn quantize(&self, img: &RgbaImage) -> (Vec<u8>, Vec<u8>) {
        let pixels = img.as_raw();
        // Sample factor 10 is NeuQuant's speed/quality sweet spot.
        let nq = color_quant::NeuQuant::new(self.sample, self.colors, pixels);
        let indices = pixels.chunks_exact(4).map(|p| nq.index_of(p) as u8).collect();
        (nq.color_map_rgb(), indices)
    }

    fn write(&mut self, img: RgbaImage, delay_cs: u16) -> Result<()> {
        let (palette, indices) = self.quantize(&img);
        let mut frame = gif::Frame::from_palette_pixels(
            self.width as u16,
            self.height as u16,
            indices,
            palette,
            None,
        );
        frame.delay = delay_cs.max(2);
        self.enc.write_frame(&frame).map_err(err)
    }
}

impl Encoder for GifEncoder {
    fn push(&mut self, frame: &Frame) -> Result<()> {
        let img = if frame.image.dimensions() == (self.width, self.height) {
            (*frame.image).clone()
        } else {
            image::imageops::resize(&*frame.image, self.width, self.height, image::imageops::FilterType::Triangle)
        };
        let at = (frame.at.as_millis() / 10) as u64;
        if let Some((start, prev)) = self.pending.take() {
            // Identical frames just extend the previous one's delay.
            if prev.as_raw() == img.as_raw() {
                self.pending = Some((start, prev));
                self.last_at_cs = at;
                return Ok(());
            }
            let delay = at.saturating_sub(start).min(u16::MAX as u64) as u16;
            self.write(prev, delay)?;
        }
        self.pending = Some((at, img));
        self.last_at_cs = at;
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        if let Some((start, img)) = self.pending.take() {
            let delay = (self.last_at_cs.saturating_sub(start) as u16).max(self.frame_cs);
            self.write(img, delay)?;
        }
        let mut w = self.enc.into_inner().map_err(err)?;
        use std::io::Write;
        w.flush()?;
        Ok(())
    }
}
