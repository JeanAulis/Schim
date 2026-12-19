//! Native Windows platform providers.

mod capture;
mod clipboard;
mod hotkey;
mod icon;
mod ime;
mod tray;
mod window;

pub use capture::WindowsScreenCapturer;
pub use clipboard::WindowsClipboard;
pub use hotkey::WindowsGlobalHotkeys;
pub use ime::WindowsImeSession;
pub use tray::WindowsStatusBar;
pub use window::{
    configure_capture_overlay_window, focus_regular_window, open_file_in_default_app,
    place_and_configure_pin_window,
};

use crate::{MediaRecorder, OcrHints, OcrProvider, PalError, RecordingConfig, RecordingSummary};
use schim_core::{OcrDocument, RgbaFrame};

#[derive(Debug, Default)]
pub struct WindowsOcrProvider;

impl WindowsOcrProvider {
    pub fn new() -> Self {
        Self
    }
}

impl OcrProvider for WindowsOcrProvider {
    fn recognize(&self, _frame: &RgbaFrame, _hints: &OcrHints) -> Result<OcrDocument, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

#[derive(Debug, Default)]
pub struct WindowsMediaRecorder;

impl WindowsMediaRecorder {
    pub fn new() -> Self {
        Self
    }
}

impl MediaRecorder for WindowsMediaRecorder {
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

pub fn has_screen_capture_permission() -> bool {
    true
}

pub fn open_screen_recording_settings() {}
pub use capture::pointer_display;
pub use window::FreezeLayer;
mod region;
pub use region::{WindowsRegionCapturer, WindowsScrollFrameOverlay};
