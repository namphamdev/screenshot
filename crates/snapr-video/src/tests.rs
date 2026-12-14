use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use image::RgbaImage;
use snapr_core::Rect;
use snapr_record::{Encoder, Frame, GifEncoder, Mp4Encoder};

use crate::*;

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("snapr-video-{}-{name}", std::process::id()))
}

/// Frame `i` is a flat colour that encodes `i` in its red channel, with a white square that
/// moves, so the encoder has real motion to deal with.
fn frame(i: u32, w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let sx = (i * 6) % (w - 40);
        if x >= sx && x < sx + 40 && y >= 20 && y < 60 {
            image::Rgba([255, 255, 255, 255])
        } else {
            image::Rgba([(i * 8 % 256) as u8, 60, 160, 255])
        }
    })
}

/// A 3 s, 30 fps MP4 (90 frames).
fn sample_mp4(name: &str) -> PathBuf {
    let path = tmp(name);
    let mut enc: Box<dyn Encoder> = Box::new(Mp4Encoder::create(&path, 320, 240, 30).unwrap());
    for i in 0..90 {
        enc.push(&Frame { image: Arc::new(frame(i, 320, 240)), at: Duration::from_millis(i as u64 * 1000 / 30) }).unwrap();
    }
    enc.finish().unwrap();
    path
}

fn sample_gif(name: &str) -> PathBuf {
    let path = tmp(name);
    let mut enc: Box<dyn Encoder> = Box::new(GifEncoder::create(&path, 200, 100, 10, 400).unwrap());
    for i in 0..20 {
        enc.push(&Frame { image: Arc::new(frame(i, 200, 100)), at: Duration::from_millis(i as u64 * 100) }).unwrap();
    }
    enc.finish().unwrap();
    path
}

fn red_at(img: &RgbaImage) -> u8 { img.get_pixel(img.width() - 4, img.height() - 4).0[0] }

fn close(a: u8, b: u8) -> bool { (a as i32 - b as i32).abs() <= 12 }

#[test]
fn mp4_opens_and_seeks_both_ways() {
    let path = sample_mp4("seek.mp4");
    let mut r = VideoReader::open(&path).unwrap();
    let info = r.info().clone();
    assert_eq!((info.width, info.height, info.format), (320, 240, Format::Mp4));
    assert!(info.frames >= 85, "frames: {}", info.frames);
    assert!((info.duration.as_secs_f64() - 3.0).abs() < 0.1, "{:?}", info.duration);
    assert!((info.fps - 30.0).abs() < 2.0);

    // Forward, then back past a key frame, then forward again.
    for t in [2000u64, 500, 2900, 100, 1500] {
        let d = r.frame_at(Duration::from_millis(t)).unwrap();
        let expect = ((d.at.as_millis() as u64 * 30 / 1000) as u32 * 8 % 256) as u8;
        assert!(close(red_at(&d.image), expect), "t={t} red={} expect={expect}", red_at(&d.image));
        assert!(d.at <= Duration::from_millis(t));
    }
    // Reading on is sequential.
    let a = r.read().unwrap().unwrap();
    let b = r.read().unwrap().unwrap();
    assert_eq!(b.index, a.index + 1);
    std::fs::remove_file(path).ok();
}

#[test]
fn gif_opens_and_composites() {
    let path = sample_gif("open.gif");
    let mut r = VideoReader::open(&path).unwrap();
    assert_eq!((r.info().width, r.info().height, r.info().format), (200, 100, Format::Gif));
    assert_eq!(r.info().frames, 20);
    assert!((r.info().duration.as_secs_f64() - 2.0).abs() < 0.05);
    let late = r.frame_at(Duration::from_millis(1550)).unwrap();
    assert_eq!(late.index, 15);
    let early = r.frame_at(Duration::from_millis(250)).unwrap();
    assert_eq!(early.index, 2);
    assert!(close(red_at(&early.image), 16));
    std::fs::remove_file(path).ok();
}

#[test]
fn edit_maps_times_through_trim_cuts_and_speed() {
    let s = Duration::from_secs;
    let ms = Duration::from_millis;
    let mut e = Edit::new(s(10));
    assert!(e.is_identity());
    e.set_trim(s(1), s(9));
    assert!(e.split(s(3)));
    assert!(e.split(s(5)));
    assert!(!e.split(ms(5050)), "too close to a split");
    e.toggle(e.segment_at(s(4)));
    assert_eq!(e.kept(), vec![(s(1), s(3)), (s(5), s(9))]);
    assert_eq!(e.output_duration(), s(6));
    assert_eq!(e.to_output(s(4)), None);
    assert_eq!(e.to_output(s(6)), Some(s(3)));
    assert_eq!(e.to_source(s(3)), s(6));
    assert_eq!(e.next_kept(s(4)), Some(s(5)));
    e.speed = 2.0;
    assert_eq!(e.output_duration(), s(3));
    assert_eq!(e.to_source(ms(1500)), s(6));
    // Trim handles keep apart.
    e.set_trim(s(8), s(2));
    assert!(e.trim_end > e.trim_start);
    e.clear_cuts();
    assert_eq!(e.segments.len(), 1);
}

#[test]
fn export_applies_trim_cut_crop_and_speed() {
    let src = sample_mp4("export-src.mp4");
    let out = tmp("export-out.mp4");
    let mut e = Edit::new(VideoReader::open(&src).unwrap().info().duration);
    e.set_trim(Duration::from_millis(500), Duration::from_millis(2500));
    e.split(Duration::from_millis(1000));
    e.split(Duration::from_millis(1500));
    e.toggle(1);
    e.crop = Some(Rect::new(10.0, 10.0, 201.0, 151.0));
    e.speed = 2.0;
    let opts = ExportOptions::original(Format::Mp4);
    let mut last = 0.0;
    let r = export(&src, &e, &opts, &out, &mut |p| last = p, &AtomicBool::new(false)).unwrap();
    assert!(!r.copied);
    assert_eq!((r.width, r.height), (200, 150));
    assert_eq!(last, 1.0);
    let back = VideoReader::open(&out).unwrap();
    // 1.5 s kept at 2x = 0.75 s.
    assert!((back.info().duration.as_secs_f64() - 0.75).abs() < 0.1, "{:?}", back.info().duration);
    assert_eq!((back.info().width, back.info().height), (200, 150));
    // The first output frame is the source frame at 0.5 s (frame 15).
    let mut back = back;
    let first = back.frame_at(Duration::ZERO).unwrap();
    assert!(close(red_at(&first.image), (15 * 8 % 256) as u8), "red={}", red_at(&first.image));
    std::fs::remove_file(src).ok();
    std::fs::remove_file(out).ok();
}

#[test]
fn unchanged_export_copies_and_compression_shrinks() {
    let src = sample_mp4("copy-src.mp4");
    let info = VideoReader::open(&src).unwrap().info().clone();
    let e = Edit::new(info.duration);
    let out = tmp("copy-out.mp4");
    let r = export(&src, &e, &ExportOptions::original(Format::Mp4), &out, &mut |_| {}, &AtomicBool::new(false)).unwrap();
    assert!(r.copied);
    assert_eq!(r.bytes, info.file_size);

    let low = ExportOptions { quality: VideoQuality::Low, resolution: Resolution::P360, frame_rate: FrameRate::Fps15, format: Format::Mp4 };
    let small = tmp("low.mp4");
    let r = export(&src, &e, &low, &small, &mut |_| {}, &AtomicBool::new(false)).unwrap();
    assert!(!r.copied);
    let back = VideoReader::open(&small).unwrap();
    assert!((back.info().fps - 15.0).abs() < 2.0, "fps {}", back.info().fps);
    assert!(r.bytes < info.file_size, "{} vs {}", r.bytes, info.file_size);
    for p in [src, out, small] {
        std::fs::remove_file(p).ok();
    }
}

#[test]
fn estimate_is_in_the_right_range() {
    let src = sample_mp4("est-src.mp4");
    let e = Edit::new(VideoReader::open(&src).unwrap().info().duration);
    for format in [Format::Mp4, Format::Gif] {
        let opts = ExportOptions { format, quality: VideoQuality::Medium, resolution: Resolution::Original, frame_rate: FrameRate::Original };
        let guess = estimate(&src, &e, &opts, &AtomicBool::new(false)).unwrap();
        let out = tmp(&format!("est.{}", format.extension()));
        let real = export(&src, &e, &opts, &out, &mut |_| {}, &AtomicBool::new(false)).unwrap().bytes;
        let ratio = guess as f64 / real as f64;
        assert!((0.5..2.0).contains(&ratio), "{format:?}: guess {guess}, real {real}");
        std::fs::remove_file(out).ok();
    }
    std::fs::remove_file(src).ok();
}

#[test]
fn mp4_to_gif_and_cancel() {
    let src = sample_mp4("gif-src.mp4");
    let e = Edit::new(VideoReader::open(&src).unwrap().info().duration);
    let out = tmp("to.gif");
    let opts = ExportOptions { format: Format::Gif, quality: VideoQuality::High, resolution: Resolution::Original, frame_rate: FrameRate::Fps10 };
    export(&src, &e, &opts, &out, &mut |_| {}, &AtomicBool::new(false)).unwrap();
    let back = VideoReader::open(&out).unwrap();
    assert_eq!(back.info().format, Format::Gif);
    assert!((25..=35).contains(&back.info().frames), "frames {}", back.info().frames);

    let cancelled = export(&src, &e, &opts, &out, &mut |_| {}, &AtomicBool::new(true));
    assert!(matches!(cancelled, Err(VideoError::Cancelled)));
    assert!(!out.exists(), "a cancelled export leaves no file");
    std::fs::remove_file(src).ok();
}

#[test]
fn everything_cut_is_an_error() {
    let src = sample_mp4("empty-src.mp4");
    let mut e = Edit::new(VideoReader::open(&src).unwrap().info().duration);
    e.toggle(0);
    let r = export(&src, &e, &ExportOptions::original(Format::Mp4), &tmp("empty.mp4"), &mut |_| {}, &AtomicBool::new(false));
    assert!(matches!(r, Err(VideoError::Empty)));
    std::fs::remove_file(src).ok();
}

#[test]
fn not_a_video_is_refused() {
    let p = tmp("not-video.txt");
    std::fs::write(&p, b"hello there, not a video").unwrap();
    assert!(matches!(VideoReader::open(&p), Err(VideoError::Open(_))));
    std::fs::remove_file(p).ok();
}
