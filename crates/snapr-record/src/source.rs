//! Where recorded frames come from.

use crate::{Frame, RecordError, Result, Shared};
use snapr_core::Rect;
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub struct Source {
    thread: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    recorder: xcap::VideoRecorder,
}

/// Frame time on the recording's own clock, with pauses taken out.
#[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
struct Clock {
    started: Option<Duration>,
    paused_at: Option<Duration>,
    paused_for: Duration,
}

#[cfg_attr(any(target_os = "macos", target_os = "windows"), allow(dead_code))]
impl Clock {
    fn new() -> Self {
        Clock { started: None, paused_at: None, paused_for: Duration::ZERO }
    }

    /// Returns `None` while paused.
    fn stamp(&mut self, raw: Duration, paused: bool) -> Option<Duration> {
        let start = *self.started.get_or_insert(raw);
        if paused {
            self.paused_at.get_or_insert(raw);
            return None;
        }
        if let Some(at) = self.paused_at.take() {
            self.paused_for += raw.saturating_sub(at);
        }
        Some(raw.saturating_sub(start).saturating_sub(self.paused_for))
    }
}

/// Time spent paused so far, by the wall clock.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn paused_so_far(shared: &Shared) -> Duration {
    shared
        .paused_total
        .lock()
        .map(|g| g.0 + g.1.map(|at| at.elapsed()).unwrap_or_default())
        .unwrap_or_default()
}

fn record_error(shared: &Shared, e: String) {
    if let Ok(mut slot) = shared.error.lock() {
        slot.get_or_insert(e);
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Source {
    pub fn start(
        rect: Rect,
        fps: u32,
        show_cursor: bool,
        tx: SyncSender<Frame>,
        shared: Arc<Shared>,
    ) -> Result<Source> {
        use xcap::{CaptureRegion, Monitor, VideoRecorderOptions};
        let src = |e: xcap::XCapError| RecordError::Source(e.to_string());
        let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let monitor = Monitor::from_point(cx as i32, cy as i32).map_err(|_| RecordError::NoDisplay)?;
        let mb = Rect::new(
            monitor.x().map_err(src)? as f64,
            monitor.y().map_err(src)? as f64,
            monitor.width().map_err(src)? as f64,
            monitor.height().map_err(src)? as f64,
        );
        let part = rect.intersect(&mb).ok_or(RecordError::NoDisplay)?;
        let region = CaptureRegion {
            x: (part.x - mb.x).round().max(0.0) as u32,
            y: (part.y - mb.y).round().max(0.0) as u32,
            width: part.w.round().max(2.0) as u32,
            height: part.h.round().max(2.0) as u32,
        };
        let options = VideoRecorderOptions::default()
            .fps(fps)
            .region(region)
            .captures_cursor(show_cursor)
            .excludes_own_windows(true)
            .channel_capacity(4);
        let (recorder, frames) = monitor.video_recorder_with_options(options).map_err(src)?;
        recorder.start().map_err(src)?;
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("snapr-capture".into())
            .spawn(move || {
                // The OS sends a frame only when the screen changes, so a still
                // screen would give a video with almost no frames. Repeat the
                // last frame at the target rate while nothing new arrives.
                let interval = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
                let t0 = Instant::now();
                let mut last: Option<(Arc<image::RgbaImage>, Duration)> = None;
                while !thread_shared.stop.load(Ordering::SeqCst) {
                    let image = match frames.recv_timeout(interval) {
                        Ok(frame) => {
                            if frame.raw.is_empty() {
                                continue; // HDR frames are not supported yet.
                            }
                            match image::RgbaImage::from_raw(frame.width, frame.height, frame.raw) {
                                Some(image) => Arc::new(crate::even(image)),
                                None => continue,
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => match &last {
                            Some((image, sent)) if t0.elapsed().saturating_sub(*sent) >= interval => Arc::clone(image),
                            _ => continue,
                        },
                        Err(_) => break,
                    };
                    let raw = t0.elapsed();
                    last = Some((Arc::clone(&image), raw));
                    if thread_shared.paused.load(Ordering::SeqCst) || thread_shared.stop.load(Ordering::SeqCst) {
                        continue;
                    }
                    // Take pauses out by the wall clock the pause button set,
                    // not by when frames happened to arrive around it.
                    let at = raw.saturating_sub(paused_so_far(&thread_shared));
                    if tx.send(Frame { image, at }).is_err() {
                        break;
                    }
                }
            })
            .map_err(RecordError::Io)?;
        Ok(Source { thread: Some(thread), shared, recorder })
    }

    pub fn stop(mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Err(e) = self.recorder.stop() {
            record_error(&self.shared, e.to_string());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl Source {
    /// Synthetic source: the fake desktop with a moving marker, so the
    /// encoders can be exercised on machines without a capture backend.
    pub fn start(
        rect: Rect,
        fps: u32,
        _show_cursor: bool,
        tx: SyncSender<Frame>,
        shared: Arc<Shared>,
    ) -> Result<Source> {
        let shots = snapr_capture::capture_all().map_err(|e| RecordError::Source(e.to_string()))?;
        let base = snapr_capture::compose(&shots, rect).ok_or(RecordError::NoDisplay)?;
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("snapr-capture".into())
            .spawn(move || {
                let start = Instant::now();
                let mut clock = Clock::new();
                let interval = Duration::from_secs_f64(1.0 / fps as f64);
                let mut n = 0u32;
                while !thread_shared.stop.load(Ordering::SeqCst) {
                    let paused = thread_shared.paused.load(Ordering::SeqCst);
                    if let Some(at) = clock.stamp(start.elapsed(), paused) {
                        let mut img = base.clone();
                        let (w, h) = img.dimensions();
                        let x0 = (n * 7) % w.max(1);
                        for y in (h / 3)..(h / 3 + 24).min(h) {
                            for x in x0..(x0 + 24).min(w) {
                                img.put_pixel(x, y, image::Rgba([255, 80, 60, 255]));
                            }
                        }
                        if tx.send(Frame { image: Arc::new(crate::even(img)), at }).is_err() {
                            break;
                        }
                        n += 1;
                    }
                    std::thread::sleep(interval);
                }
            })
            .map_err(RecordError::Io)?;
        let _ = record_error;
        Ok(Source { thread: Some(thread), shared })
    }

    pub fn stop(mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Clock;
    use std::time::Duration;

    #[test]
    fn clock_skips_pauses() {
        let ms = Duration::from_millis;
        let mut c = Clock::new();
        assert_eq!(c.stamp(ms(1000), false), Some(ms(0)));
        assert_eq!(c.stamp(ms(1100), false), Some(ms(100)));
        assert_eq!(c.stamp(ms(1200), true), None);
        assert_eq!(c.stamp(ms(1500), true), None);
        assert_eq!(c.stamp(ms(1600), false), Some(ms(200)));
    }
}
