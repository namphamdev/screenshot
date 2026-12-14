//! Shared types for Snapr: geometry, settings, the list of actions with their default
//! shortcuts, and output file naming. Nothing here touches the OS beyond reading and writing the
//! settings file, so all of it is unit tested on every platform.

pub mod actions;
pub mod geom;
pub mod naming;
pub mod paths;
pub mod settings;

pub use actions::Action;
pub use geom::{Point, Rect};
pub use settings::{ImageFormat, Settings, VideoQuality};
