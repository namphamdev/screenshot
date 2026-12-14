//! Capture history: every capture is kept (a full copy plus a small
//! thumbnail) so it can be reopened, copied or annotated later, even when
//! the user never saved it.
//!
//! Layout on disk:
//! ```text
//! history/
//!   index.json          newest first
//!   items/<id>.<ext>    the capture itself
//!   thumbs/<id>.png     up to 360 px on the long side
//! ```

use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const THUMB_MAX: u32 = 360;
const INDEX: &str = "index.json";
const MAX_ENTRIES: usize = 2000;

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Image(#[from] image::ImageError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("no such history item")]
    Missing,
}

pub type Result<T> = std::result::Result<T, HistoryError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Screenshot,
    Window,
    Scrolling,
    Video,
    Gif,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Screenshot => "Screenshot",
            Kind::Window => "Window",
            Kind::Scrolling => "Scrolling",
            Kind::Video => "Video",
            Kind::Gif => "GIF",
        }
    }

    pub fn is_image(self) -> bool {
        matches!(self, Kind::Screenshot | Kind::Window | Kind::Scrolling)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    /// Seconds since the Unix epoch.
    pub created: u64,
    pub width: u32,
    pub height: u32,
    /// File name inside `items/`.
    pub file: String,
    /// Where the user saved it, if they did.
    #[serde(default)]
    pub saved_to: Option<PathBuf>,
}

#[derive(Debug)]
pub struct History {
    dir: PathBuf,
    entries: Vec<Entry>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A small thumbnail that keeps the aspect ratio.
pub fn thumbnail(img: &RgbaImage, max: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w <= max && h <= max {
        return img.clone();
    }
    let scale = max as f64 / w.max(h) as f64;
    let tw = ((w as f64 * scale).round() as u32).max(1);
    let th = ((h as f64 * scale).round() as u32).max(1);
    image::imageops::thumbnail(img, tw, th)
}

impl History {
    /// Open (or create) the history folder. A damaged index starts over
    /// empty rather than failing.
    pub fn open(dir: impl Into<PathBuf>) -> Result<History> {
        let dir = dir.into();
        std::fs::create_dir_all(dir.join("items"))?;
        std::fs::create_dir_all(dir.join("thumbs"))?;
        let entries = match std::fs::read(dir.join(INDEX)) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                log::warn!("history index unreadable, starting over: {e}");
                Vec::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(History { dir, entries })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn item_path(&self, entry: &Entry) -> PathBuf {
        self.dir.join("items").join(&entry.file)
    }

    pub fn thumb_path(&self, entry: &Entry) -> PathBuf {
        self.dir.join("thumbs").join(format!("{}.png", entry.id))
    }

    fn new_id(&self) -> String {
        let base = format!("{:x}", SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0));
        let mut id = base.clone();
        let mut n = 1;
        while self.get(&id).is_some() {
            n += 1;
            id = format!("{base}-{n}");
        }
        id
    }

    fn save_index(&self) -> Result<()> {
        let tmp = self.dir.join("index.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.entries)?)?;
        std::fs::rename(tmp, self.dir.join(INDEX))?;
        Ok(())
    }

    /// Keep an image capture.
    pub fn add_image(&mut self, img: &RgbaImage, kind: Kind) -> Result<Entry> {
        let id = self.new_id();
        let file = format!("{id}.png");
        img.save(self.dir.join("items").join(&file))?;
        let entry = Entry {
            id,
            kind,
            created: now_secs(),
            width: img.width(),
            height: img.height(),
            file,
            saved_to: None,
        };
        thumbnail(img, THUMB_MAX).save(self.thumb_path(&entry))?;
        self.push(entry)
    }

    /// Keep a recording. The file is copied in; `poster` is a frame used
    /// for the thumbnail.
    pub fn add_file(&mut self, path: &Path, kind: Kind, poster: &RgbaImage) -> Result<Entry> {
        let id = self.new_id();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin")
            .to_ascii_lowercase();
        let file = format!("{id}.{ext}");
        std::fs::copy(path, self.dir.join("items").join(&file))?;
        let entry = Entry {
            id,
            kind,
            created: now_secs(),
            width: poster.width(),
            height: poster.height(),
            file,
            saved_to: Some(path.to_path_buf()),
        };
        thumbnail(poster, THUMB_MAX).save(self.thumb_path(&entry))?;
        self.push(entry)
    }

    fn push(&mut self, entry: Entry) -> Result<Entry> {
        self.entries.insert(0, entry.clone());
        while self.entries.len() > MAX_ENTRIES {
            if let Some(old) = self.entries.pop() {
                self.delete_files(&old);
            }
        }
        self.save_index()?;
        Ok(entry)
    }

    pub fn mark_saved(&mut self, id: &str, path: &Path) -> Result<()> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or(HistoryError::Missing)?;
        entry.saved_to = Some(path.to_path_buf());
        self.save_index()
    }

    /// Replace the stored pixels of an image entry (after annotating).
    pub fn update_image(&mut self, id: &str, img: &RgbaImage) -> Result<()> {
        let entry = self.get(id).cloned().ok_or(HistoryError::Missing)?;
        img.save(self.item_path(&entry))?;
        thumbnail(img, THUMB_MAX).save(self.thumb_path(&entry))?;
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.width = img.width();
            e.height = img.height();
        }
        self.save_index()
    }

    pub fn load_image(&self, id: &str) -> Result<RgbaImage> {
        let entry = self.get(id).ok_or(HistoryError::Missing)?;
        Ok(image::open(self.item_path(entry))?.to_rgba8())
    }

    pub fn load_thumb(&self, id: &str) -> Result<RgbaImage> {
        let entry = self.get(id).ok_or(HistoryError::Missing)?;
        Ok(image::open(self.thumb_path(entry))?.to_rgba8())
    }

    fn delete_files(&self, entry: &Entry) {
        let _ = std::fs::remove_file(self.item_path(entry));
        let _ = std::fs::remove_file(self.thumb_path(entry));
    }

    pub fn remove(&mut self, id: &str) -> Result<()> {
        let pos = self
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or(HistoryError::Missing)?;
        let entry = self.entries.remove(pos);
        self.delete_files(&entry);
        self.save_index()
    }

    pub fn clear(&mut self) -> Result<()> {
        for entry in std::mem::take(&mut self.entries) {
            self.delete_files(&entry);
        }
        self.save_index()
    }

    /// Drop entries older than `days`. `0` keeps everything.
    pub fn prune(&mut self, days: u32) -> Result<usize> {
        if days == 0 {
            return Ok(0);
        }
        let cutoff = now_secs().saturating_sub(days as u64 * 86_400);
        let (keep, drop): (Vec<Entry>, Vec<Entry>) =
            self.entries.drain(..).partition(|e| e.created >= cutoff);
        self.entries = keep;
        for entry in &drop {
            self.delete_files(entry);
        }
        if !drop.is_empty() {
            self.save_index()?;
        }
        Ok(drop.len())
    }

    #[cfg(test)]
    fn backdate(&mut self, id: &str, secs: u64) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.created = e.created.saturating_sub(secs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "snapr-history-test-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn add_list_reopen_remove() {
        let dir = tmp();
        let img = RgbaImage::from_pixel(800, 400, image::Rgba([1, 2, 3, 255]));
        let mut h = History::open(&dir).unwrap();
        let a = h.add_image(&img, Kind::Screenshot).unwrap();
        let b = h.add_image(&img, Kind::Window).unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(h.entries()[0].id, b.id, "newest first");
        let thumb = h.load_thumb(&a.id).unwrap();
        assert_eq!(thumb.width(), THUMB_MAX);
        assert_eq!(thumb.height(), THUMB_MAX / 2);

        let mut h = History::open(&dir).unwrap();
        assert_eq!(h.entries().len(), 2);
        assert_eq!(h.load_image(&a.id).unwrap().dimensions(), (800, 400));
        h.remove(&a.id).unwrap();
        assert!(!dir.join("items").join(&a.file).exists());
        assert_eq!(History::open(&dir).unwrap().entries().len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn prune_old_entries() {
        let dir = tmp();
        let img = RgbaImage::new(10, 10);
        let mut h = History::open(&dir).unwrap();
        let old = h.add_image(&img, Kind::Screenshot).unwrap();
        h.add_image(&img, Kind::Screenshot).unwrap();
        h.backdate(&old.id, 40 * 86_400);
        assert_eq!(h.prune(30).unwrap(), 1);
        assert_eq!(h.entries().len(), 1);
        assert_eq!(h.prune(0).unwrap(), 0);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn broken_index_starts_empty() {
        let dir = tmp();
        std::fs::write(dir.join(INDEX), b"{not json").unwrap();
        assert!(History::open(&dir).unwrap().entries().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }
}
