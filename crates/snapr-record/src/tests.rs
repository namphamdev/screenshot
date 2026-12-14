use super::*;

fn tmp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("snapr-record-{}-{name}", std::process::id()))
}

fn frames(n: u32, w: u32, h: u32) -> Vec<Frame> {
    (0..n)
        .map(|i| Frame {
            image: std::sync::Arc::new(RgbaImage::from_fn(w, h, |x, y| {
                image::Rgba([((x + i * 5) % 255) as u8, (y % 255) as u8, 120, 255])
            })),
            at: Duration::from_millis(i as u64 * 33),
        })
        .collect()
}

#[test]
fn mp4_has_header_and_samples() {
    let path = tmp("a.mp4");
    let mut enc: Box<dyn Encoder> = Box::new(Mp4Encoder::create(&path, 320, 240, 30).unwrap());
    for f in frames(20, 320, 240) {
        enc.push(&f).unwrap();
    }
    enc.finish().unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");
    let reader = mp4::Mp4Reader::read_header(std::io::Cursor::new(&bytes), bytes.len() as u64).unwrap();
    let track = reader.tracks().values().next().unwrap();
    assert_eq!(track.width(), 320);
    assert!(track.sample_count() >= 18, "samples: {}", track.sample_count());
    std::fs::remove_file(path).ok();
}

#[test]
fn gif_decodes_and_scales_down() {
    let path = tmp("b.gif");
    let mut enc: Box<dyn Encoder> = Box::new(GifEncoder::create(&path, 400, 200, 15, 200).unwrap());
    let mut list = frames(6, 400, 200);
    // A repeated frame is merged into the previous one.
    list[3].image = list[2].image.clone();
    for f in list {
        enc.push(&f).unwrap();
    }
    enc.finish().unwrap();
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    let mut dec = opts.read_info(std::fs::File::open(&path).unwrap()).unwrap();
    assert_eq!((dec.width(), dec.height()), (200, 100));
    let mut count = 0;
    while dec.read_next_frame().unwrap().is_some() {
        count += 1;
    }
    assert_eq!(count, 5);
    std::fs::remove_file(path).ok();
}

#[test]
fn recorder_end_to_end_with_pause() {
    let path = tmp("c.mp4");
    let rec = Recorder::start(Options {
        rect: Rect::new(100.0, 100.0, 300.0, 200.0),
        format: Format::Mp4,
        fps: 20,
        show_cursor: true,
        gif_max_width: 960,
        out: path.clone(),
    })
    .unwrap();
    std::thread::sleep(Duration::from_millis(400));
    rec.set_paused(true);
    std::thread::sleep(Duration::from_millis(200));
    rec.set_paused(false);
    std::thread::sleep(Duration::from_millis(300));
    let out = rec.stop().unwrap();
    assert!(out.frames > 5);
    assert!(out.duration < Duration::from_millis(850), "{:?}", out.duration);
    assert!(std::fs::metadata(&path).unwrap().len() > 1000);
    std::fs::remove_file(path).ok();
}

#[test]
fn even_trims_odd_sizes() {
    let img = even(RgbaImage::new(11, 7));
    assert_eq!(img.dimensions(), (10, 6));
}
