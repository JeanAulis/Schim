//! Clean platform stubs for Windows and Linux (Tier 1 Win & Tier 2 Linux queued after macOS).

use schim_core::{MonitorTopology, OcrDocument, RgbaFrame, WindowRectInfo};

use crate::{
    CapturedDisplayFrame, ClipboardProvider, MediaRecorder, OcrHints, OcrProvider, PalError,
    RecordingConfig, RecordingSummary, ScreenCapturer,
};

#[derive(Debug, Default)]
pub struct StubPlatform;

impl ScreenCapturer for StubPlatform {
    fn displays(&self) -> Result<MonitorTopology, PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn capture_all_displays(&self) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn window_hierarchy(&self) -> Result<Vec<WindowRectInfo>, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

impl ClipboardProvider for StubPlatform {
    fn copy_text(&self, _text: &str) -> Result<(), PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn copy_png_bytes(&self, _png_bytes: &[u8]) -> Result<(), PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn copy_rgba_frame(&self, _frame: &RgbaFrame) -> Result<(), PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

impl OcrProvider for StubPlatform {
    fn recognize(&self, _frame: &RgbaFrame, _hints: &OcrHints) -> Result<OcrDocument, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

impl MediaRecorder for StubPlatform {
    fn start(&mut self, _config: RecordingConfig) -> Result<(), PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn pause(&mut self) -> Result<(), PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn resume(&mut self) -> Result<(), PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn stop(self: Box<Self>) -> Result<RecordingSummary, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}
