use crate::PalError;
use schim_core::{OcrLine, OcrQuad, OcrWord, RectF};

pub const MISSING_PACK: &str = "No Windows OCR language pack installed";

fn check_languages(count: u32) -> Result<(), PalError> {
    if count == 0 {
        Err(PalError::OcrFailed(MISSING_PACK.into()))
    } else {
        Ok(())
    }
}

fn line(text: String, tokens: Vec<(String, RectF)>, scale: f32) -> Option<OcrLine> {
    let scale = scale.max(0.1);
    let words: Vec<_> = tokens
        .into_iter()
        .map(|(text, r)| OcrWord {
            text,
            quad: OcrQuad::from_rect(RectF::new(
                r.x / scale,
                r.y / scale,
                r.width / scale,
                r.height / scale,
            )),
        })
        .collect();
    let bounds = words
        .iter()
        .map(|w| w.quad.bounding_rect())
        .reduce(RectF::union)?;
    // WinRT exposes no confidence score.
    Some(OcrLine {
        text,
        words,
        quad: OcrQuad::from_rect(bounds),
        confidence: 1.0,
    })
}

#[cfg(windows)]
pub use native::WindowsOcrProvider;
#[cfg(windows)]
mod native {
    use super::*;
    use crate::{OcrHints, OcrProvider};
    use schim_core::{OcrDocument, RgbaFrame};
    use windows::{
        Globalization::Language,
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        core::{Error, HSTRING},
    };

    #[derive(Debug, Default)]
    pub struct WindowsOcrProvider;
    impl WindowsOcrProvider {
        pub fn new() -> Self {
            Self
        }
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: balanced with successful initialization on this worker thread.
            unsafe { RoUninitialize() }
        }
    }
    fn failed(e: Error) -> PalError {
        PalError::OcrFailed(format!("Windows.Media.Ocr: {e}"))
    }
    impl OcrProvider for WindowsOcrProvider {
        fn recognize(&self, frame: &RgbaFrame, hints: &OcrHints) -> Result<OcrDocument, PalError> {
            // SAFETY: the synchronous worker keeps the apartment alive through recognition.
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
                .map_err(|e| PalError::OcrFailed(format!("WinRT initialization failed: {e}")))?;
            let _apartment = Apartment;
            let languages = OcrEngine::AvailableRecognizerLanguages().map_err(failed)?;
            check_languages(languages.Size().map_err(failed)?)?;
            let max = OcrEngine::MaxImageDimension().map_err(failed)?;
            let (w, h) = (frame.width, frame.height);
            if w == 0
                || h == 0
                || w > max
                || h > max
                || u64::from(w) * u64::from(h) * 4 != frame.data.len() as u64
            {
                return Err(PalError::OcrFailed(format!(
                    "Invalid OCR frame {w}x{h}, maximum dimension {max}"
                )));
            }
            let engine = if hints.language_codes.is_empty() {
                OcrEngine::TryCreateFromUserProfileLanguages()
                    .or_else(|_| OcrEngine::TryCreateFromLanguage(&languages.GetAt(0)?))
                    .map_err(failed)?
            } else {
                hints
                    .language_codes
                    .iter()
                    .find_map(|tag| {
                        let lang = Language::CreateLanguage(&HSTRING::from(tag.as_str())).ok()?;
                        OcrEngine::TryCreateFromLanguage(&lang).ok()
                    })
                    .ok_or_else(|| PalError::OcrFailed(MISSING_PACK.into()))?
            };
            recognize(&engine, frame).map_err(failed)
        }
    }
    fn recognize(engine: &OcrEngine, frame: &RgbaFrame) -> windows::core::Result<OcrDocument> {
        let writer = DataWriter::new()?;
        let mut pixels = frame.data.clone();
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }
        writer.WriteBytes(&pixels)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            frame.width as i32,
            frame.height as i32,
        )?;
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        let mut doc = OcrDocument {
            language_tags: vec![engine.RecognizerLanguage()?.LanguageTag()?.to_string()],
            lines: vec![],
        };
        let lines = result.Lines()?;
        for i in 0..lines.Size()? {
            let row = lines.GetAt(i)?;
            let words = row.Words()?;
            let mut tokens = vec![];
            for j in 0..words.Size()? {
                let word = words.GetAt(j)?;
                let r = word.BoundingRect()?;
                tokens.push((
                    word.Text()?.to_string(),
                    RectF::new(r.X, r.Y, r.Width, r.Height),
                ));
            }
            if let Some(row) = line(row.Text()?.to_string(), tokens, frame.scale_factor) {
                doc.lines.push(row);
            }
        }
        Ok(doc)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_language() {
        assert!(matches!(check_languages(0),Err(PalError::OcrFailed(s)) if s==MISSING_PACK));
        assert!(check_languages(1).is_ok());
    }
    #[test]
    fn mixed_words_at_double_scale() {
        let row = line(
            "中文 Schim".into(),
            vec![
                ("中文".into(), RectF::new(20., 10., 40., 20.)),
                ("Schim".into(), RectF::new(70., 12., 60., 20.)),
            ],
            2.,
        )
        .unwrap();
        assert_eq!(
            row.words[0].quad.bounding_rect(),
            RectF::new(10., 5., 20., 10.)
        );
        assert_eq!(
            row.words[1].quad.bounding_rect(),
            RectF::new(35., 6., 30., 10.)
        );
        assert_eq!(row.quad.bounding_rect(), RectF::new(10., 5., 55., 11.));
    }
}
