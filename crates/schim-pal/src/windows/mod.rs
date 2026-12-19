//! Native Windows platform providers.

mod capture;
mod clipboard;
mod components;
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

mod ocr;
use crate::{MediaRecorder, PalError, RecordingConfig, RecordingSummary};
pub use components::*;
pub use ocr::{MISSING_PACK, WindowsOcrProvider};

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
