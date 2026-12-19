//! Unified OS-dispatched Platform Abstraction Layer facade.
//!
//! `schim-app` imports solely from `schim_pal::platform` and `schim_pal::paths`
//! so platform backends remain strictly isolated per OS.

use schim_core::{DisplayId, LogicalRect};

use crate::{
    ClipboardProvider, MediaRecorder, OcrProvider, PalError, RegionCapturer, ScreenCapturer,
};

#[cfg(target_os = "macos")]
mod imp {
    pub use crate::macos::{
        MacClipboard as PlatformClipboard, MacGlobalHotkeys as PlatformGlobalHotkeys,
        MacMediaRecorder as PlatformRecorder, MacRegionCapturer as PlatformRegionCapturer,
        MacScreenCapturer as PlatformCapturer, MacScrollFrameOverlay as PlatformScrollFrameOverlay,
        MacStatusBar as PlatformStatusBar, MacStatusToast as PlatformStatusToast,
        MacVisionOcr as PlatformOcr, NativeImeSession as PlatformImeSession, RecordingFrame,
        choose_directory_dialog, choose_save_file_dialog, configure_capture_overlay_window,
        configure_recording_done_hud, current_app_bundle_path, current_bundle_short_version,
        download_file_with_progress, fetch_text_url, focus_regular_window,
        has_screen_capture_permission, install_dmg_into_app_bundle, install_optional_component,
        is_update_target_writable, open_file_in_default_app, open_screen_recording_settings,
        open_url_in_browser, place_and_configure_pin_window, probe_optional_component,
        schedule_relaunch_app, show_optional_component_prompt, show_warning_alert,
    };
}

#[cfg(not(target_os = "macos"))]
mod imp {
    #[cfg(not(windows))]
    pub use crate::stubs::{
        RecordingFrame, StubGlobalHotkeys as PlatformGlobalHotkeys,
        StubImeSession as PlatformImeSession, StubPlatform as PlatformCapturer,
        StubPlatform as PlatformClipboard, StubPlatform as PlatformOcr,
        StubPlatform as PlatformRecorder, StubRegionCapturer as PlatformRegionCapturer,
        StubScrollFrameOverlay as PlatformScrollFrameOverlay, StubStatusBar as PlatformStatusBar,
        configure_capture_overlay_window, configure_recording_done_hud, focus_regular_window,
        has_screen_capture_permission, install_optional_component, open_file_in_default_app,
        open_screen_recording_settings, place_and_configure_pin_window, probe_optional_component,
        show_optional_component_prompt,
    };
    pub use crate::stubs::{
        StubStatusToast as PlatformStatusToast, choose_directory_dialog, choose_save_file_dialog,
        current_app_bundle_path, current_bundle_short_version, download_file_with_progress,
        fetch_text_url, install_dmg_into_app_bundle, is_update_target_writable,
        open_url_in_browser, schedule_relaunch_app, show_warning_alert,
    };
    #[cfg(windows)]
    pub use crate::windows::{
        RecordingFrame, WindowsClipboard as PlatformClipboard,
        WindowsGlobalHotkeys as PlatformGlobalHotkeys, WindowsImeSession as PlatformImeSession,
        WindowsMediaRecorder as PlatformRecorder, WindowsOcrProvider as PlatformOcr,
        WindowsRegionCapturer as PlatformRegionCapturer, WindowsScreenCapturer as PlatformCapturer,
        WindowsScrollFrameOverlay as PlatformScrollFrameOverlay,
        WindowsStatusBar as PlatformStatusBar, configure_capture_overlay_window,
        configure_recording_done_hud, focus_regular_window, has_screen_capture_permission,
        install_optional_component, open_file_in_default_app, open_screen_recording_settings,
        place_and_configure_pin_window, probe_optional_component, show_optional_component_prompt,
    };
}

#[cfg(target_os = "macos")]
pub use crate::macos::window::{FreezeLayer, pointer_display, show_capture_input_window};

#[cfg(windows)]
pub use crate::windows::{FreezeLayer, pointer_display};

#[cfg(not(any(windows, target_os = "macos")))]
pub fn pointer_display(_: &schim_core::MonitorTopology) -> Option<DisplayId> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
pub struct FreezeLayer;

#[cfg(not(any(windows, target_os = "macos")))]
impl FreezeLayer {
    pub fn show(
        _: &impl raw_window_handle::HasWindowHandle,
        _: &crate::CapturePreview,
    ) -> Result<Self, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn show_capture_input_window(
    window: &impl raw_window_handle::HasWindowHandle,
    rect: LogicalRect,
) -> Result<u32, PalError> {
    configure_capture_overlay_window(window, Some(rect)).map(|_| 0)
}

pub use imp::{
    PlatformCapturer, PlatformClipboard, PlatformGlobalHotkeys, PlatformImeSession, PlatformOcr,
    PlatformRecorder, PlatformRegionCapturer, PlatformScrollFrameOverlay, PlatformStatusBar,
    PlatformStatusToast, RecordingFrame, choose_directory_dialog, choose_save_file_dialog,
    configure_capture_overlay_window, configure_recording_done_hud, current_app_bundle_path,
    current_bundle_short_version, download_file_with_progress, fetch_text_url,
    focus_regular_window, has_screen_capture_permission, install_dmg_into_app_bundle,
    install_optional_component, is_update_target_writable, open_file_in_default_app,
    open_screen_recording_settings, open_url_in_browser, place_and_configure_pin_window,
    probe_optional_component, schedule_relaunch_app, show_optional_component_prompt,
    show_warning_alert,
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
    // POSIX precedence.
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|key| std::env::var(key).ok())
        .filter(|v| !v.is_empty() && v != "C" && v != "POSIX")
        .collect()
}

/// The OS double-click interval, clamped to a sane range; falls back to
/// [`schim_core::DEFAULT_DOUBLE_CLICK_INTERVAL`] where the OS doesn't report one.
pub fn double_click_interval() -> std::time::Duration {
    #[cfg(target_os = "macos")]
    {
        let secs = crate::macos::double_click_interval_secs();
        if secs.is_finite() && secs > 0.0 {
            return std::time::Duration::from_secs_f64(secs.clamp(0.15, 2.0));
        }
    }
    schim_core::DEFAULT_DOUBLE_CLICK_INTERVAL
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

pub fn open_region_capturer(
    display_id: DisplayId,
    region_logical: LogicalRect,
) -> Result<Box<dyn RegionCapturer>, PalError> {
    Ok(Box::new(PlatformRegionCapturer::open(
        display_id,
        region_logical,
    )?))
}

/// Formats the current local wall-clock time as `"YYYY-MM-DD HH:MM:SS"` without extra crates.
pub fn local_timestamp_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    #[cfg(unix)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct Tm {
            tm_sec: i32,
            tm_min: i32,
            tm_hour: i32,
            tm_mday: i32,
            tm_mon: i32,
            tm_year: i32,
            tm_wday: i32,
            tm_yday: i32,
            tm_isdst: i32,
            tm_gmtoff: isize,
            tm_zone: *const std::ffi::c_char,
        }
        unsafe extern "C" {
            fn localtime_r(timep: *const isize, result: *mut Tm) -> *mut Tm;
        }
        let time_val = secs as isize;
        let mut tm = Tm::default();
        // SAFETY: `time_val` and `tm` are valid stack locals for `localtime_r`.
        let ptr = unsafe { localtime_r(&time_val, &mut tm) };
        if !ptr.is_null() {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
                tm.tm_sec
            );
        }
    }

    let hh = (secs / 3600) % 24;
    let mm = (secs / 60) % 60;
    let ss = secs % 60;
    format!("{hh:02}:{mm:02}:{ss:02}")
}

// Windows logical coordinates scale only within a monitor. Round both
// endpoints independently so adjacent selections share a pixel boundary.
#[cfg(any(windows, test))]
pub(crate) fn region_pixels(
    origin: (i32, i32),
    size: schim_core::PhysicalSize,
    scale: f64,
    r: LogicalRect,
) -> Option<[i32; 4]> {
    if ![r.x, r.y, r.right(), r.bottom(), scale]
        .into_iter()
        .all(f64::is_finite)
        || scale <= 0.0
    {
        return None;
    }
    let edge = |v: f64, limit: u32| (v * scale).round().clamp(0., limit.into()) as i32;
    let (l, t, r, b) = (
        edge(r.x, size.width),
        edge(r.y, size.height),
        edge(r.right(), size.width),
        edge(r.bottom(), size.height),
    );
    if l >= r || t >= b {
        return None;
    }
    Some([
        origin.0.checked_add(l)?,
        origin.1.checked_add(t)?,
        origin.0.checked_add(r)?,
        origin.1.checked_add(b)?,
    ])
}

#[cfg(test)]
#[test]
fn region_clips_before_translating_negative_monitor_origin() {
    let pixels = |r| {
        region_pixels(
            (-1920, -120),
            schim_core::PhysicalSize::new(1920, 1080),
            1.5,
            r,
        )
    };
    assert_eq!(
        pixels(LogicalRect::new(-10., 1., 1300., 900.)),
        Some([-1920, -118, 0, 960])
    );
    assert_eq!(
        pixels(LogicalRect::new(1., 0., 1., 10.)),
        Some([-1918, -120, -1917, -105])
    );
    assert_eq!(pixels(LogicalRect::new(1280., 0., 10., 10.)), None);
    assert_eq!(pixels(LogicalRect::new(f64::NAN, 0., 10., 10.)), None);
}
#[cfg(all(test, not(windows)))]
#[path = "windows/recording_data.rs"]
mod recording_data;
#[cfg(all(test, not(windows)))]
#[path = "windows/ocr.rs"]
mod windows_ocr_tests;

#[cfg(all(test, not(windows)))]
#[path = "windows/components.rs"]
mod windows_component_tests;
