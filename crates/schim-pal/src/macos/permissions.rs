//! macOS permission checks and System Settings deep-links.

use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::NSString;

/// Returns `true` if Screen Recording TCC permission has already been granted.
pub fn has_screen_capture_permission() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Requests Screen Recording permission (opens OS prompt on first invocation).
pub fn request_screen_capture_permission() -> bool {
    CGRequestScreenCaptureAccess()
}

/// Opens macOS System Settings directly on Privacy & Security -> Screen Recording,
/// requesting permission first so macOS automatically registers Schim.app in the TCC list.
pub fn open_screen_recording_settings() {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSURL;

    if !CGPreflightScreenCaptureAccess() {
        let _ = CGRequestScreenCaptureAccess();
    }

    let url_str = NSString::from_str(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
    );
    if let Some(url) = NSURL::URLWithString(&url_str) {
        let ws = NSWorkspace::sharedWorkspace();
        let _ = ws.openURL(&url);
    }
}
