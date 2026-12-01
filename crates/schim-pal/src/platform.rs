//! Unified OS-dispatched Platform Abstraction Layer facade.
//!
//! `schim-app` imports solely from `schim_pal::platform` and `schim_pal::paths`
//! so platform backends remain strictly isolated per OS.

use crate::{ClipboardProvider, MediaRecorder, OcrProvider, ScreenCapturer};

#[cfg(target_os = "macos")]
mod imp {
    pub use crate::macos::{
        configure_capture_overlay_window, focus_regular_window, has_screen_capture_permission,
        open_file_in_default_app, open_screen_recording_settings, place_and_configure_pin_window,
        MacClipboard as PlatformClipboard, MacGlobalHotkeys as PlatformGlobalHotkeys,
        MacMediaRecorder as PlatformRecorder, MacScreenCapturer as PlatformCapturer,
        MacStatusBar as PlatformStatusBar, MacVisionOcr as PlatformOcr,
        NativeImeSession as PlatformImeSession,
    };
}

#[cfg(target_os = "windows")]
mod imp {
    pub use crate::windows::{
        configure_capture_overlay_window, focus_regular_window, has_screen_capture_permission,
        open_file_in_default_app, open_screen_recording_settings, place_and_configure_pin_window,
        WindowsClipboard as PlatformClipboard, WindowsGlobalHotkeys as PlatformGlobalHotkeys,
        WindowsImeSession as PlatformImeSession, WindowsMediaRecorder as PlatformRecorder,
        WindowsOcrProvider as PlatformOcr, WindowsScreenCapturer as PlatformCapturer,
        WindowsStatusBar as PlatformStatusBar,
    };
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    pub use crate::stubs::{
        configure_capture_overlay_window, focus_regular_window, has_screen_capture_permission,
        open_file_in_default_app, open_screen_recording_settings, place_and_configure_pin_window,
        StubGlobalHotkeys as PlatformGlobalHotkeys, StubImeSession as PlatformImeSession,
        StubPlatform as PlatformCapturer, StubPlatform as PlatformClipboard,
        StubPlatform as PlatformOcr, StubPlatform as PlatformRecorder,
        StubStatusBar as PlatformStatusBar,
    };
}

pub use imp::{
    configure_capture_overlay_window, focus_regular_window, has_screen_capture_permission,
    open_file_in_default_app, open_screen_recording_settings, place_and_configure_pin_window,
    PlatformCapturer, PlatformClipboard, PlatformGlobalHotkeys, PlatformImeSession, PlatformOcr,
    PlatformRecorder, PlatformStatusBar,
};

/// The user's preferred UI languages, most preferred first, as BCP 47 or POSIX
/// tags (`zh-Hans-CN`, `en_US.UTF-8`). Feed into `schim_core::Language::resolve`.
pub fn preferred_languages() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        let langs = crate::macos::preferred_languages();
        if !langs.is_empty() {
            return langs;
        }
    }
    // POSIX precedence; Windows backends can replace this with GetUserPreferredUILanguages.
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .filter(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .collect()
}

/// Hands memory the allocator is still caching after large frees (released screenshots,
/// staging copies) back to the OS. Returns the number of bytes released. Cheap; call when the
/// app goes idle.
pub fn release_free_heap_memory() -> usize {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: libmalloc API; a null zone means "every zone", goal 0 means "all you can".
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

pub fn default_capturer() -> Box<dyn ScreenCapturer> {
    Box::new(PlatformCapturer::new())
}

pub fn default_clipboard() -> Box<dyn ClipboardProvider> {
    Box::new(PlatformClipboard::new())
}

pub fn default_ocr() -> Box<dyn OcrProvider> {
    Box::new(PlatformOcr::new())
}

pub fn default_recorder() -> Box<dyn MediaRecorder> {
    Box::new(PlatformRecorder::new())
}
