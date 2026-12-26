//! macOS NSPasteboard clipboard integration for text, file URLs, and Retina PNG images.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use schim_core::RgbaFrame;
use schim_core::recording::resolve_clipboard_file_path;

use crate::{ClipboardProvider, PalError};

static PASTEBOARD_LOCK: Mutex<()> = Mutex::new(());

fn lock_pasteboard() -> MutexGuard<'static, ()> {
    PASTEBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Default)]
pub struct MacClipboard;

impl MacClipboard {
    pub fn new() -> Self {
        Self
    }
}

/// Writes a single existing local file as an `NSURL` pasteboard item without reading file contents.
///
/// Using `NSPasteboard::writeObjects` with `NSURL` populates `public.file-url` and lets AppKit
/// bridge legacy `NSFilenamesPboardType` and text representations automatically with O(1) memory.
fn write_file_url_to_pasteboard(pb: &NSPasteboard, path: &Path) -> Result<(), PalError> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let resolved = resolve_clipboard_file_path(path, &cwd)
        .map_err(|msg| PalError::ClipboardFailed(msg.into()))?;
    if !resolved.is_file() {
        return Err(PalError::ClipboardFailed(format!(
            "recording file does not exist or is not a regular file: {}",
            resolved.display()
        )));
    }
    let path_str = resolved.to_str().ok_or_else(|| {
        PalError::ClipboardFailed("recording file path is not valid UTF-8".into())
    })?;
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path_str), false);
    let item = ProtocolObject::<dyn NSPasteboardWriting>::from_retained(url);
    let objects = NSArray::from_retained_slice(&[item]);
    pb.clearContents();
    if pb.writeObjects(&objects) {
        Ok(())
    } else {
        Err(PalError::ClipboardFailed(
            "NSPasteboard failed to write file URL".into(),
        ))
    }
}

impl ClipboardProvider for MacClipboard {
    fn change_count(&self) -> Option<isize> {
        let _guard = lock_pasteboard();
        objc2::rc::autoreleasepool(|_| Some(NSPasteboard::generalPasteboard().changeCount()))
    }

    fn read_text(&self) -> Option<String> {
        let _guard = lock_pasteboard();
        objc2::rc::autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            unsafe { pb.stringForType(NSPasteboardTypeString) }.map(|s| s.to_string())
        })
    }

    fn copy_text(&self, text: &str) -> Result<(), PalError> {
        let _guard = lock_pasteboard();
        objc2::rc::autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            pb.clearContents();
            let ns_str = NSString::from_str(text);
            let ok = unsafe { pb.setString_forType(&ns_str, NSPasteboardTypeString) };
            if ok {
                Ok(())
            } else {
                Err(PalError::ClipboardFailed(
                    "NSPasteboard failed to write UTF-8 text".into(),
                ))
            }
        })
    }

    fn copy_file_url(&self, path: &Path) -> Result<(), PalError> {
        let _guard = lock_pasteboard();
        objc2::rc::autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            write_file_url_to_pasteboard(&pb, path)
        })
    }

    fn copy_png_bytes(&self, png_bytes: &[u8]) -> Result<(), PalError> {
        let _guard = lock_pasteboard();
        objc2::rc::autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            pb.clearContents();
            let ns_data = NSData::with_bytes(png_bytes);
            let ok = unsafe { pb.setData_forType(Some(&ns_data), NSPasteboardTypePNG) };
            if ok {
                Ok(())
            } else {
                Err(PalError::ClipboardFailed(
                    "NSPasteboard failed to write PNG data".into(),
                ))
            }
        })
    }

    fn copy_rgba_frame(&self, frame: &RgbaFrame) -> Result<(), PalError> {
        let png_bytes = encode_rgba_frame_as_png(frame)?;
        self.copy_png_bytes(&png_bytes)
    }
}

/// Encodes an `RgbaFrame` into a lossless PNG with Retina `pHYs` DPI metadata.
pub fn encode_rgba_frame_as_png(frame: &RgbaFrame) -> Result<Vec<u8>, PalError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, frame.width, frame.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Set physical pixel density so macOS Preview/Slack/Pages pastes at logical size on Retina.
        let ppm = ((72.0 * frame.scale_factor) / 0.0254).round().max(1.0) as u32;
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: ppm,
            yppu: ppm,
            unit: png::Unit::Meter,
        }));
        let mut writer = encoder
            .write_header()
            .map_err(|e| PalError::ClipboardFailed(e.to_string()))?;
        writer
            .write_image_data(&frame.data)
            .map_err(|e| PalError::ClipboardFailed(e.to_string()))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::NSPasteboardTypeFileURL;

    #[test]
    fn write_file_url_populates_pasteboard_without_reading_file() {
        let dir = std::env::temp_dir().join(format!(
            "schim-pb-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("clip test.mp4");
        // Empty regular file is enough; clipboard writes only the file URL metadata.
        std::fs::write(&file, b"").unwrap();

        let pb = NSPasteboard::pasteboardWithUniqueName();
        let result = write_file_url_to_pasteboard(&pb, &file);
        assert!(
            result.is_ok(),
            "expected file URL write to succeed: {result:?}"
        );

        let types: Vec<String> = pb
            .types()
            .map(|arr| {
                (0..arr.count())
                    .map(|i| arr.objectAtIndex(i).to_string())
                    .collect()
            })
            .unwrap_or_default();
        assert!(
            types.iter().any(|t| t == "public.file-url"),
            "expected public.file-url in pasteboard types: {types:?}"
        );

        let url_str = unsafe { pb.stringForType(NSPasteboardTypeFileURL) }
            .expect("public.file-url string")
            .to_string();
        let parsed = NSURL::URLWithString(&NSString::from_str(&url_str)).expect("valid file URL");
        let parsed_path = parsed.path().expect("file path").to_string();
        assert_eq!(Path::new(&parsed_path), file.as_path());

        // Missing files and directories must be rejected without touching the pasteboard.
        assert!(write_file_url_to_pasteboard(&pb, &dir).is_err());
        assert!(write_file_url_to_pasteboard(&pb, &dir.join("missing.mp4")).is_err());
        assert!(write_file_url_to_pasteboard(&pb, Path::new("")).is_err());

        pb.clearContents();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_read_text_calls_do_not_crash() {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    for _ in 0..10 {
                        let _ = MacClipboard::new().read_text();
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
    }
}
