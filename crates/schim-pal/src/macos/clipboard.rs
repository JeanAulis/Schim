//! macOS NSPasteboard clipboard integration for text and Retina PNG images.

use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString};
use objc2_foundation::{NSData, NSString};
use schim_core::RgbaFrame;

use crate::{ClipboardProvider, PalError};

#[derive(Debug, Default)]
pub struct MacClipboard;

impl MacClipboard {
    pub fn new() -> Self {
        Self
    }
}

impl ClipboardProvider for MacClipboard {
    fn change_count(&self) -> Option<isize> {
        Some(NSPasteboard::generalPasteboard().changeCount())
    }

    fn copy_text(&self, text: &str) -> Result<(), PalError> {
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
    }

    fn copy_png_bytes(&self, png_bytes: &[u8]) -> Result<(), PalError> {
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
