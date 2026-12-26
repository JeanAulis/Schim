//! macOS native Platform Abstraction Layer implementations.

pub mod capture;
pub mod clipboard;
pub mod components;
pub mod hotkey;
pub mod ime;
pub mod ocr;
pub mod permissions;
pub mod recorder;
pub mod translation;
pub mod tray;
pub mod updater;
pub mod window;

pub use capture::{
    MacRegionCapturer, MacScreenCapturer, enumerate_cg_displays, enumerate_onscreen_windows,
};
pub use clipboard::{MacClipboard, encode_rgba_frame_as_png};
pub use components::{
    install_optional_component, probe_optional_component, show_optional_component_prompt,
};
pub use hotkey::MacGlobalHotkeys;
pub use ime::NativeImeSession;
pub use ocr::MacVisionOcr;
pub use permissions::{
    has_screen_capture_permission, open_screen_recording_settings,
    request_screen_capture_permission,
};
pub use recorder::MacMediaRecorder;
pub use tray::{MacStatusBar, preferred_languages};
pub use updater::{
    current_app_bundle_path, current_bundle_short_version, download_file_with_progress,
    fetch_text_url, install_dmg_into_app_bundle, is_update_target_writable, schedule_relaunch_app,
};
pub use window::{
    MacScrollFrameOverlay, MacStatusToast, RecordingFrame, appkit_view_and_window,
    choose_directory_dialog, choose_save_file_dialog, configure_capture_overlay_window,
    configure_pin_window, configure_recording_done_hud, double_click_interval_secs,
    focus_regular_window, open_file_in_default_app, open_url_in_browser,
    place_and_configure_pin_window, set_window_top_left_frame, show_warning_alert,
};
