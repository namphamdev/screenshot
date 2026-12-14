//! H.264 in an MP4 container.

use crate::{Encoder, Frame, Quality, RecordError, Result};
use bytes::Bytes;
use mp4::{AvcConfig, FourCC, MediaConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig, TrackType};
use openh264::encoder::{BitRate, Encoder as H264, EncoderConfig, FrameRate, FrameType, IntraFramePeriod, UsageType};
use openh264::formats::{RgbaSliceU8, YUVBuffer};
use openh264::OpenH264API;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

const TIMESCALE: u32 = 1000;

pub struct Mp4Encoder {
    h264: H264,
    yuv: YUVBuffer,
    width: u32,
    height: u32,
    out: Option<Mp4Writer<BufWriter<File>>>,
    file: Option<BufWriter<File>>,
    pending: Option<(u64, bool, Vec<u8>)>,
    sps: Vec<u8>,
    pps: Vec<u8>,
    frame_ms: u32,
}

fn strip_start_code(nal: &[u8]) -> &[u8] {
    if nal.starts_with(&[0, 0, 0, 1]) {
        &nal[4..]
    } else if nal.starts_with(&[0, 0, 1]) {
        &nal[3..]
    } else {
        nal
    }
}

fn err(e: impl std::fmt::Display) -> RecordError {
    RecordError::Encode(e.to_string())
}

impl Mp4Encoder {
    pub fn create(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self> {
        Self::with_quality(path, width, height, fps, Quality::RECORDING)
    }

    /// Like [`Mp4Encoder::create`], with the bitrate taken from `quality`.
    pub fn with_quality(path: &Path, width: u32, height: u32, fps: u32, quality: Quality) -> Result<Self> {
        let (width, height) = ((width & !1).max(2), (height & !1).max(2));
        let fps = fps.clamp(1, 60);
        let bps = quality.bitrate(width, height, fps);
        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .bitrate(BitRate::from_bps(bps))
            .max_frame_rate(FrameRate::from_hz(fps as f32))
            .intra_frame_period(IntraFramePeriod::from_num_frames(fps * 4))
            .skip_frames(false);
        let h264 = H264::with_api_config(OpenH264API::from_source(), config).map_err(err)?;
        let file = BufWriter::new(File::create(path)?);
        Ok(Mp4Encoder {
            h264,
            yuv: YUVBuffer::new(width as usize, height as usize),
            width,
            height,
            out: None,
            file: Some(file),
            pending: None,
            sps: Vec::new(),
            pps: Vec::new(),
            frame_ms: (1000 / fps.max(1)).max(1),
        })
    }

    fn write_pending(&mut self, next_ms: Option<u64>) -> Result<()> {
        let Some((start, sync, data)) = self.pending.take() else {
            return Ok(());
        };
        if self.out.is_none() {
            let file = self.file.take().ok_or_else(|| err("writer gone"))?;
            let mut writer = Mp4Writer::write_start(
                file,
                &Mp4Config {
                    major_brand: FourCC::from(*b"isom"),
                    minor_version: 512,
                    compatible_brands: vec![
                        FourCC::from(*b"isom"),
                        FourCC::from(*b"iso2"),
                        FourCC::from(*b"avc1"),
                        FourCC::from(*b"mp41"),
                    ],
                    timescale: TIMESCALE,
                },
            )
            .map_err(err)?;
            writer
                .add_track(&TrackConfig {
                    track_type: TrackType::Video,
                    timescale: TIMESCALE,
                    language: "und".into(),
                    media_conf: MediaConfig::AvcConfig(AvcConfig {
                        width: self.width as u16,
                        height: self.height as u16,
                        seq_param_set: self.sps.clone(),
                        pic_param_set: self.pps.clone(),
                    }),
                })
                .map_err(err)?;
            self.out = Some(writer);
        }
        let duration = next_ms
            .map(|n| n.saturating_sub(start).max(1) as u32)
            .unwrap_or(self.frame_ms);
        let writer = self.out.as_mut().ok_or_else(|| err("writer gone"))?;
        writer
            .write_sample(
                1,
                &Mp4Sample {
                    start_time: start,
                    duration,
                    rendering_offset: 0,
                    is_sync: sync,
                    bytes: Bytes::from(data),
                },
            )
            .map_err(err)
    }
}

impl Encoder for Mp4Encoder {
    fn push(&mut self, frame: &Frame) -> Result<()> {
        let img = if frame.image.dimensions() == (self.width, self.height) {
            std::borrow::Cow::Borrowed(&*frame.image)
        } else {
            std::borrow::Cow::Owned(image::imageops::resize(
                &*frame.image,
                self.width,
                self.height,
                image::imageops::FilterType::Triangle,
            ))
        };
        self.yuv
            .read_rgba8(RgbaSliceU8::new(img.as_raw(), (self.width as usize, self.height as usize)));
        let bitstream = self.h264.encode(&self.yuv).map_err(err)?;
        if matches!(bitstream.frame_type(), FrameType::Skip | FrameType::Invalid) {
            return Ok(());
        }
        let sync = matches!(bitstream.frame_type(), FrameType::IDR | FrameType::I);
        let mut sample = Vec::new();
        for l in 0..bitstream.num_layers() {
            let Some(layer) = bitstream.layer(l) else { continue };
            for n in 0..layer.nal_count() {
                let Some(nal) = layer.nal_unit(n) else { continue };
                let nal = strip_start_code(nal);
                let Some(&head) = nal.first() else { continue };
                match head & 0x1f {
                    7 => self.sps = nal.to_vec(),
                    8 => self.pps = nal.to_vec(),
                    _ => {
                        sample.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                        sample.extend_from_slice(nal);
                    }
                }
            }
        }
        if sample.is_empty() {
            return Ok(());
        }
        let at = frame.at.as_millis() as u64;
        // The first sample must be a key frame and needs SPS/PPS to exist.
        if self.out.is_none() && self.pending.is_none() && (!sync || self.sps.is_empty()) {
            return Ok(());
        }
        self.write_pending(Some(at))?;
        self.pending = Some((at, sync, sample));
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<()> {
        self.write_pending(None)?;
        match self.out.take() {
            Some(mut writer) => {
                writer.write_end().map_err(err)?;
                use std::io::Write;
                writer.into_writer().flush()?;
                Ok(())
            }
            None => Err(err("no video frames were encoded")),
        }
    }
}
