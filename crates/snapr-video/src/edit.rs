//! What to do to a video: trim, cut parts out, crop and change speed. Times are in the source
//! video's clock unless a name says "output".

use std::time::Duration;

use snapr_core::Rect;

/// The shortest piece the editor keeps or creates.
pub const MIN_PIECE: Duration = Duration::from_millis(100);

/// A stretch of the source between two split points, kept or cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: Duration,
    pub end: Duration,
    pub keep: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Length of the source video.
    pub duration: Duration,
    pub trim_start: Duration,
    pub trim_end: Duration,
    /// Covers the whole source, in order, without gaps.
    pub segments: Vec<Segment>,
    /// Area to keep, in source pixels.
    pub crop: Option<Rect>,
    /// Playback speed: 2.0 plays twice as fast.
    pub speed: f32,
}

impl Edit {
    pub fn new(duration: Duration) -> Edit {
        Edit {
            duration,
            trim_start: Duration::ZERO,
            trim_end: duration,
            segments: vec![Segment { start: Duration::ZERO, end: duration, keep: true }],
            crop: None,
            speed: 1.0,
        }
    }

    /// True when the edit changes nothing.
    pub fn is_identity(&self) -> bool {
        self.trim_start.is_zero()
            && self.trim_end >= self.duration
            && self.segments.iter().all(|s| s.keep)
            && self.crop.is_none()
            && (self.speed - 1.0).abs() < 1e-3
    }

    /// Moves the trim handles, keeping at least [`MIN_PIECE`] between them.
    pub fn set_trim(&mut self, start: Duration, end: Duration) {
        let end = end.min(self.duration);
        let start = start.min(end.saturating_sub(MIN_PIECE.min(self.duration)));
        let end = end.max(start + MIN_PIECE.min(self.duration)).min(self.duration);
        self.trim_start = start;
        self.trim_end = end;
    }

    pub fn set_trim_start(&mut self, t: Duration) { self.set_trim(t, self.trim_end) }
    pub fn set_trim_end(&mut self, t: Duration) { self.set_trim(self.trim_start, t) }

    /// The segment that holds `t`.
    pub fn segment_at(&self, t: Duration) -> usize {
        self.segments.iter().position(|s| t < s.end).unwrap_or(self.segments.len().saturating_sub(1))
    }

    /// Splits the segment under `t` in two. Returns false when `t` is too close to an existing
    /// split or an end.
    pub fn split(&mut self, t: Duration) -> bool {
        let i = self.segment_at(t);
        let s = self.segments[i];
        if t < s.start + MIN_PIECE || t + MIN_PIECE > s.end {
            return false;
        }
        self.segments[i].end = t;
        self.segments.insert(i + 1, Segment { start: t, end: s.end, keep: s.keep });
        true
    }

    /// Cuts segment `i` out, or brings it back.
    pub fn toggle(&mut self, i: usize) {
        if let Some(s) = self.segments.get_mut(i) {
            s.keep = !s.keep;
        }
    }

    /// Removes every split and brings every cut part back.
    pub fn clear_cuts(&mut self) {
        self.segments = vec![Segment { start: Duration::ZERO, end: self.duration, keep: true }];
    }

    /// The source ranges that make it into the output, in order, joined where they touch.
    pub fn kept(&self) -> Vec<(Duration, Duration)> {
        let mut out: Vec<(Duration, Duration)> = Vec::new();
        for s in self.segments.iter().filter(|s| s.keep) {
            let a = s.start.max(self.trim_start);
            let b = s.end.min(self.trim_end);
            if b <= a {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.1 == a => last.1 = b,
                _ => out.push((a, b)),
            }
        }
        out
    }

    fn speed(&self) -> f64 { (self.speed as f64).clamp(0.1, 16.0) }

    /// How long the output plays.
    pub fn output_duration(&self) -> Duration {
        let total: Duration = self.kept().iter().map(|(a, b)| *b - *a).sum();
        total.div_f64(self.speed())
    }

    /// Where source time `t` lands in the output, or `None` when it's cut.
    pub fn to_output(&self, t: Duration) -> Option<Duration> {
        let mut acc = Duration::ZERO;
        for (a, b) in self.kept() {
            if t >= a && t < b {
                return Some((acc + (t - a)).div_f64(self.speed()));
            }
            acc += b - a;
        }
        None
    }

    /// The source time that plays at output time `t`.
    pub fn to_source(&self, t: Duration) -> Duration {
        let mut left = t.mul_f64(self.speed());
        let kept = self.kept();
        for (a, b) in &kept {
            let len = *b - *a;
            if left < len {
                return *a + left;
            }
            left -= len;
        }
        kept.last().map(|r| r.1).unwrap_or(self.trim_end)
    }

    /// `t` itself when it is kept, else the start of the next kept range.
    pub fn next_kept(&self, t: Duration) -> Option<Duration> {
        self.kept().into_iter().find(|(_, b)| t < *b).map(|(a, _)| a.max(t))
    }

    /// The crop rectangle in whole pixels, inside a `width` × `height` frame, with even sides
    /// (H.264 needs them).
    pub fn crop_px(&self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let Some(c) = self.crop else { return (0, 0, width & !1, height & !1) };
        let x = (c.x.max(0.0).round() as u32).min(width.saturating_sub(2));
        let y = (c.y.max(0.0).round() as u32).min(height.saturating_sub(2));
        let w = (c.w.round() as u32).clamp(2, width - x) & !1;
        let h = (c.h.round() as u32).clamp(2, height - y) & !1;
        (x, y, w.max(2), h.max(2))
    }
}
