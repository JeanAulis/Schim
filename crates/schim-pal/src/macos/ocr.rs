//! macOS Vision.framework zero-bundle offline OCR engine with CJK+Latin support.

use std::ffi::c_void;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo,
};
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{
    VNImageOption, VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedTextObservation,
    VNRequest, VNRequestTextRecognitionLevel,
};
use schim_core::{OcrDocument, OcrLine, OcrQuad, OcrWord, RectF, RgbaFrame};

use crate::{OcrHints, OcrProvider, PalError};

#[derive(Debug, Default)]
pub struct MacVisionOcr;

impl MacVisionOcr {
    pub fn new() -> Self {
        Self
    }
}

impl OcrProvider for MacVisionOcr {
    fn recognize(&self, frame: &RgbaFrame, hints: &OcrHints) -> Result<OcrDocument, PalError> {
        // Vision hands back autoreleased results; drain them here, since the OCR worker
        // process has no AppKit event loop to do it.
        objc2::rc::autoreleasepool(|_| recognize_in_pool(frame, hints))
    }
}

fn recognize_in_pool(frame: &RgbaFrame, hints: &OcrHints) -> Result<OcrDocument, PalError> {
    let cg_img = rgba_frame_to_cg_image(frame)?;
    let request = unsafe { VNRecognizeTextRequest::init(VNRecognizeTextRequest::alloc()) };

    request.setRecognitionLevel(if hints.accurate {
        VNRequestTextRecognitionLevel::Accurate
    } else {
        VNRequestTextRecognitionLevel::Fast
    });
    request.setUsesLanguageCorrection(true);
    request.setAutomaticallyDetectsLanguage(true);

    // Filter requested ISO language tags against languages supported by this macOS Vision revision.
    let supported: Vec<String> = unsafe {
        request
            .supportedRecognitionLanguagesAndReturnError()
            .map(|arr| {
                (0..arr.count())
                    .map(|i| arr.objectAtIndex(i).to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let requested = if hints.language_codes.is_empty() {
        vec!["zh-Hans".into(), "zh-Hant".into(), "en-US".into()]
    } else {
        hints.language_codes.clone()
    };
    let selected: Vec<Retained<NSString>> = requested
        .iter()
        .filter(|lang| supported.is_empty() || supported.iter().any(|s| s == *lang))
        .map(|s| NSString::from_str(s))
        .collect();
    if !selected.is_empty() {
        let lang_arr = NSArray::from_retained_slice(&selected);
        request.setRecognitionLanguages(&lang_arr);
    }

    let empty_opts: Retained<NSDictionary<VNImageOption, objc2::runtime::AnyObject>> =
        NSDictionary::new();
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            &cg_img,
            &empty_opts,
        )
    };

    let base_req: Retained<VNRequest> = Retained::into_super(Retained::into_super(request.clone()));
    let requests = NSArray::from_retained_slice(&[base_req]);
    handler
        .performRequests_error(&requests)
        .map_err(|e| PalError::OcrFailed(e.localizedDescription().to_string()))?;

    let log_w = frame.width as f32 / frame.scale_factor.max(0.1);
    let log_h = frame.height as f32 / frame.scale_factor.max(0.1);
    let mut lines = Vec::new();

    if let Some(results) = request.results() {
        for i in 0..results.count() {
            let obs: Retained<VNRecognizedTextObservation> = results.objectAtIndex(i);
            let candidates = obs.topCandidates(1);
            if candidates.count() == 0 {
                continue;
            }
            let best = candidates.objectAtIndex(0);
            let text = best.string().to_string();
            if text.trim().is_empty() {
                continue;
            }
            let confidence = best.confidence();

            // Vision normalized boundingBox has bottom-left origin; flip Y to top-left logical.
            let bbox = unsafe { obs.boundingBox() };
            let x = (bbox.origin.x as f32) * log_w;
            let w = (bbox.size.width as f32) * log_w;
            let h = (bbox.size.height as f32) * log_h;
            let y = (1.0 - (bbox.origin.y as f32) - (bbox.size.height as f32)) * log_h;
            let line_rect = RectF::new(x, y, w.max(1.0), h.max(1.0));
            let words = build_proportional_words(&text, line_rect);

            lines.push(OcrLine {
                text,
                quad: OcrQuad::from_rect(line_rect),
                confidence,
                words,
            });
        }
    }

    // Sort reading order top-to-bottom, left-to-right.
    lines.sort_by(|a, b| {
        let ra = a.quad.bounding_rect();
        let rb = b.quad.bounding_rect();
        ra.y.total_cmp(&rb.y).then_with(|| ra.x.total_cmp(&rb.x))
    });

    Ok(OcrDocument {
        lines,
        language_tags: requested,
    })
}

/// Converts a straight RGBA8 `RgbaFrame` into a CoreGraphics `CGImage` for Vision analysis.
pub fn rgba_frame_to_cg_image(frame: &RgbaFrame) -> Result<CFRetained<CGImage>, PalError> {
    let cs = CGColorSpace::new_device_rgb()
        .ok_or_else(|| PalError::OcrFailed("CGColorSpaceCreateDeviceRGB returned null".into()))?;
    let mut premul = frame.data.clone();
    for px in premul.as_chunks_mut::<4>().0 {
        if px[3] < 255 {
            let a = u16::from(px[3]);
            px[0] = ((u16::from(px[0]) * a) / 255) as u8;
            px[1] = ((u16::from(px[1]) * a) / 255) as u8;
            px[2] = ((u16::from(px[2]) * a) / 255) as u8;
        }
    }

    let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    let bytes_per_row = (frame.width as usize) * 4;
    let ctx = unsafe {
        CGBitmapContextCreate(
            premul.as_mut_ptr().cast::<c_void>(),
            frame.width as usize,
            frame.height as usize,
            8,
            bytes_per_row,
            Some(&cs),
            info,
        )
    }
    .ok_or_else(|| PalError::OcrFailed("CGBitmapContextCreate failed".into()))?;

    CGBitmapContextCreateImage(Some(&ctx))
        .ok_or_else(|| PalError::OcrFailed("CGBitmapContextCreateImage failed".into()))
}

/// Splits a recognized line into proportional word/CJK token spans for Live-Text partial selection.
fn build_proportional_words(text: &str, line_rect: RectF) -> Vec<OcrWord> {
    let tokens = tokenize_for_live_text(text);
    if tokens.is_empty() {
        return Vec::new();
    }
    let total_weight: f32 = tokens.iter().map(|t| token_weight(t)).sum();
    if total_weight <= 1e-4 {
        return Vec::new();
    }

    let mut words = Vec::with_capacity(tokens.len());
    let mut cursor_x = line_rect.x;
    for tok in tokens {
        let w = line_rect.width * (token_weight(&tok) / total_weight);
        if !tok.trim().is_empty() {
            words.push(OcrWord {
                text: tok,
                quad: OcrQuad::from_rect(RectF::new(
                    cursor_x,
                    line_rect.y,
                    w.max(2.0),
                    line_rect.height,
                )),
            });
        }
        cursor_x += w;
    }
    words
}

fn tokenize_for_live_text(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut latin_buf = String::new();

    for ch in text.chars() {
        if ch.is_whitespace() {
            if !latin_buf.is_empty() {
                tokens.push(std::mem::take(&mut latin_buf));
            }
            tokens.push(" ".to_string());
        } else if is_cjk_or_wide(ch) {
            if !latin_buf.is_empty() {
                tokens.push(std::mem::take(&mut latin_buf));
            }
            tokens.push(ch.to_string());
        } else {
            latin_buf.push(ch);
        }
    }
    if !latin_buf.is_empty() {
        tokens.push(latin_buf);
    }
    tokens
}

fn is_cjk_or_wide(ch: char) -> bool {
    let code = ch as u32;
    (0x4E00..=0x9FFF).contains(&code)
        || (0x3400..=0x4DBF).contains(&code)
        || (0x3040..=0x30FF).contains(&code)
        || (0xAC00..=0xD7AF).contains(&code)
}

fn token_weight(tok: &str) -> f32 {
    tok.chars()
        .map(|c| {
            if c.is_whitespace() {
                0.35
            } else if is_cjk_or_wide(c) {
                1.0
            } else {
                0.56
            }
        })
        .sum::<f32>()
        .max(0.25)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::{NSColor, NSFont, NSGraphicsContext, NSStringDrawing};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_core_graphics::CGContext;
    use objc2_foundation::{NSDictionary, NSString};

    #[test]
    fn vision_ocr_recognizes_rendered_text_with_top_left_quads() {
        let w = 480u32;
        let h = 160u32;
        let mut buf = vec![255u8; (w * h * 4) as usize];
        let cs = CGColorSpace::new_device_rgb().unwrap();
        let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
        let ctx = unsafe {
            CGBitmapContextCreate(
                buf.as_mut_ptr().cast(),
                w as usize,
                h as usize,
                8,
                (w * 4) as usize,
                Some(&cs),
                info,
            )
        }
        .unwrap();

        // Fill white background and draw crisp dark text in the upper half (y=[95..140] in CG Y-up)
        CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 1.0, 1.0, 1.0);
        CGContext::fill_rect(
            Some(&ctx),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)),
        );

        unsafe {
            let ns_ctx = NSGraphicsContext::graphicsContextWithCGContext_flipped(&ctx, false);
            NSGraphicsContext::setCurrentContext(Some(&ns_ctx));
            let text = NSString::from_str("Schim OCR 2026");
            let font = NSFont::boldSystemFontOfSize(34.0);
            let color = NSColor::blackColor();
            let attrs = NSDictionary::from_slices(
                &[
                    objc2_app_kit::NSFontAttributeName,
                    objc2_app_kit::NSForegroundColorAttributeName,
                ],
                &[font.as_ref(), color.as_ref()],
            );
            text.drawAtPoint_withAttributes(CGPoint::new(28.0, 96.0), Some(&attrs));
            NSGraphicsContext::setCurrentContext(None);
        }
        CGContext::flush(Some(&ctx));
        drop(ctx);

        let frame = RgbaFrame::new(w, h, 2.0, buf).unwrap();
        let doc = MacVisionOcr::new()
            .recognize(&frame, &OcrHints::default())
            .expect("Vision OCR should succeed");
        let merged = doc.merged_text();
        assert!(
            merged.contains("Schim") && merged.contains("2026"),
            "unexpected Vision OCR text: {merged:?}"
        );
        // Logical height is 80.0; text drawn in upper half should have top-left Y < 40.0
        let first_rect = doc.lines[0].quad.bounding_rect();
        assert!(
            first_rect.y < 40.0,
            "expected flipped top-left Y < 40, got {:?}",
            first_rect
        );
    }
}
