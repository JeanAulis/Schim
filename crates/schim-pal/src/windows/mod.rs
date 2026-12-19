//! Native Windows platform providers.

mod capture;
mod clipboard;
mod recording_data;
mod recording_frame;
pub use recording_frame::{RecordingFrame, configure_recording_done_hud};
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
pub use components::*;
pub use ocr::{MISSING_PACK, WindowsOcrProvider};

mod recording;
mod recording_mp4;
pub use recording::WindowsMediaRecorder;

pub fn has_screen_capture_permission() -> bool {
    true
}

pub fn open_screen_recording_settings() {}
pub use capture::pointer_display;
pub use window::FreezeLayer;
mod region;
pub use region::{WindowsRegionCapturer, WindowsScrollFrameOverlay};
