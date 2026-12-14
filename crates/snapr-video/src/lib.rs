//! Video editing for Snapr recordings: decoding MP4 (H.264) and GIF files frame by frame,
//! an [`Edit`] that describes trim, cuts, crop and speed, and [`export`] which renders an edit
//! to MP4 or GIF at a chosen size, frame rate and compression, with a size [`estimate`].
//!
//! Decoding uses the same OpenH264 build the recorder encodes with, so Snapr's own recordings
//! (Constrained Baseline, no B-frames) always open. Files from other apps may use H.264
//! features OpenH264 can't decode; those fail with a clear error.
//!
//! Recordings have no sound yet, so there is no audio track to mute or keep.

mod decode;
mod edit;
mod export;

pub use decode::{Decoded, VideoInfo, VideoReader};
pub use edit::{Edit, Segment};
pub use export::{ExportOptions, ExportResult, FrameRate, Progress, Resolution, estimate, export, output_fps, output_size};
pub use snapr_core::VideoQuality;
pub use snapr_record::Format;

#[derive(Debug, thiserror::Error)]
pub enum VideoError {
    #[error("this video can't be opened: {0}")]
    Open(String),
    #[error("couldn't decode the video: {0}")]
    Decode(String),
    #[error("couldn't write the video: {0}")]
    Encode(String),
    #[error("nothing is left to export: every part of the video is cut")]
    Empty,
    #[error("export cancelled")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<snapr_record::RecordError> for VideoError {
    fn from(e: snapr_record::RecordError) -> Self {
        match e {
            snapr_record::RecordError::Io(e) => VideoError::Io(e),
            other => VideoError::Encode(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, VideoError>;

#[cfg(test)]
mod tests;
