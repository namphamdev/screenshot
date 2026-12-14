//! Text recognition with the engine built into the operating system:
//! Apple Vision on macOS, `Windows.Media.Ocr` on Windows. Nothing is sent
//! over the network and no model ships with the app.

use image::RgbaImage;

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("text recognition is not available on this system")]
    Unsupported,
    #[error("no OCR language is installed")]
    NoLanguage,
    #[error("text recognition failed: {0}")]
    Engine(String),
}

pub type Result<T> = std::result::Result<T, OcrError>;

/// Recognize the text in an image. Lines come back top to bottom,
/// separated by `\n`.
pub fn recognize(img: &RgbaImage) -> Result<String> {
    if img.width() < 4 || img.height() < 4 {
        return Ok(String::new());
    }
    let text = imp::recognize(&prepare(img))?;
    Ok(tidy(&text))
}

/// Whether OCR can run here.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Small captures read badly; scale them up so text is ~20 px tall.
fn prepare(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let short = w.min(h);
    let factor = if short < 80 { 3 } else if short < 200 { 2 } else { 1 };
    let max = 4096;
    let (mut tw, mut th) = (w * factor, h * factor);
    if tw.max(th) > max {
        let s = max as f64 / tw.max(th) as f64;
        tw = ((tw as f64 * s) as u32).max(1);
        th = ((th as f64 * s) as u32).max(1);
    }
    if (tw, th) == (w, h) {
        img.clone()
    } else {
        image::imageops::resize(img, tw, th, image::imageops::FilterType::CatmullRom)
    }
}

/// Trim trailing spaces and collapse runs of blank lines.
fn tidy(text: &str) -> String {
    let mut out = Vec::new();
    let mut blank = false;
    for line in text.lines().map(str::trim_end) {
        if line.is_empty() {
            if !blank && !out.is_empty() {
                out.push(String::new());
            }
            blank = true;
        } else {
            out.push(line.to_string());
            blank = false;
        }
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{OcrError, Result};
    use image::RgbaImage;
    use objc2::AllocAnyThread;
    use objc2_foundation::{NSArray, NSData, NSDictionary};
    use objc2_vision::{
        VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
    };

    pub fn recognize(img: &RgbaImage) -> Result<String> {
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| OcrError::Engine(e.to_string()))?;
        objc2::rc::autoreleasepool(|_| {
            let data = NSData::with_bytes(&png);
            let options = NSDictionary::new();
            let handler = VNImageRequestHandler::initWithData_options(
                VNImageRequestHandler::alloc(),
                &data,
                &options,
            );
            let request = VNRecognizeTextRequest::new();
            request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
            request.setUsesLanguageCorrection(true);
            request.setAutomaticallyDetectsLanguage(true);
            let as_request: &VNRequest = &request;
            let requests = NSArray::from_slice(&[as_request]);
            handler
                .performRequests_error(&requests)
                .map_err(|e| OcrError::Engine(e.localizedDescription().to_string()))?;
            let mut lines: Vec<(f64, f64, String)> = Vec::new();
            if let Some(results) = request.results() {
                for obs in results.iter() {
                    let candidates = obs.topCandidates(1);
                    let Some(best) = candidates.firstObject() else { continue };
                    // SAFETY: plain struct getter on a valid observation.
                    let bbox = unsafe { obs.boundingBox() };
                    // Vision's origin is bottom-left; sort top-down.
                    let top = 1.0 - (bbox.origin.y + bbox.size.height);
                    lines.push((top, bbox.origin.x, best.string().to_string()));
                }
            }
            lines.sort_by(|a, b| {
                let same_row = (a.0 - b.0).abs() < 0.01;
                if same_row {
                    a.1.total_cmp(&b.1)
                } else {
                    a.0.total_cmp(&b.0)
                }
            });
            Ok(lines.into_iter().map(|l| l.2).collect::<Vec<_>>().join("\n"))
        })
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::{OcrError, Result};
    use image::RgbaImage;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

    fn e(err: windows::core::Error) -> OcrError {
        OcrError::Engine(err.message().to_string())
    }

    pub fn recognize(img: &RgbaImage) -> Result<String> {
        // Already-initialized threads return an error we can ignore.
        // SAFETY: initializes WinRT for this thread; harmless if repeated.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| OcrError::NoLanguage)?;
        let max = OcrEngine::MaxImageDimension().unwrap_or(10_000);
        let img = if img.width().max(img.height()) > max {
            let s = max as f64 / img.width().max(img.height()) as f64;
            image::imageops::resize(
                img,
                ((img.width() as f64 * s) as u32).max(1),
                ((img.height() as f64 * s) as u32).max(1),
                image::imageops::FilterType::Triangle,
            )
        } else {
            img.clone()
        };
        let (w, h) = img.dimensions();
        let mut bgra = img.into_raw();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let writer = DataWriter::new().map_err(e)?;
        writer.WriteBytes(&bgra).map_err(e)?;
        let buffer = writer.DetachBuffer().map_err(e)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            w as i32,
            h as i32,
        )
        .map_err(e)?;
        let result = engine.RecognizeAsync(&bitmap).map_err(e)?.join().map_err(e)?;
        let mut out = Vec::new();
        for line in result.Lines().map_err(e)? {
            out.push(line.Text().map_err(e)?.to_string());
        }
        Ok(out.join("\n"))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use super::{OcrError, Result};

    pub fn recognize(_img: &image::RgbaImage) -> Result<String> {
        Err(OcrError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_collapses_blank_runs() {
        assert_eq!(tidy("a  \n\n\n b\n\n"), "a\n\n b");
        assert_eq!(tidy("\n\nx"), "x");
    }

    #[test]
    fn small_images_are_upscaled_within_limits() {
        let small = RgbaImage::new(300, 40);
        assert_eq!(prepare(&small).dimensions(), (900, 120));
        let big = RgbaImage::new(5000, 1000);
        assert!(prepare(&big).width() <= 4096);
    }

    #[test]
    fn tiny_input_is_empty_text() {
        assert_eq!(recognize(&RgbaImage::new(2, 2)).unwrap(), "");
    }
}
