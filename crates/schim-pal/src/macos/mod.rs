//! macOS native Platform Abstraction Layer implementations.

pub mod capture;
pub mod clipboard;
pub mod hotkey;
pub mod ime;
pub mod ocr;
pub mod permissions;
pub mod recorder;
pub mod tray;
pub mod window;

pub use capture::{enumerate_cg_displays, enumerate_onscreen_windows, MacScreenCapturer};
pub use clipboard::{encode_rgba_frame_as_png, MacClipboard};
pub use hotkey::MacGlobalHotkeys;
pub use ime::NativeImeSession;
pub use ocr::MacVisionOcr;
pub use permissions::{
    has_screen_capture_permission, open_screen_recording_settings,
    request_screen_capture_permission,
};
pub use recorder::MacMediaRecorder;
pub use tray::{preferred_languages, MacStatusBar};
pub use window::{
    appkit_view_and_window, choose_directory_dialog, configure_capture_overlay_window,
    configure_pin_window, focus_regular_window, open_file_in_default_app,
    place_and_configure_pin_window, set_window_top_left_frame,
};
