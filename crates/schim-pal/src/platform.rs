//! Unified OS-dispatched Platform Abstraction Layer facade.
//!
//! `schim-app` imports solely from `schim_pal::platform` and `schim_pal::paths`
//! so platform backends remain strictly isolated per OS.

use schim_core::{DisplayId, LogicalRect};

use crate::{
    ClipboardProvider, MediaRecorder, OcrProvider, PalError, RegionCapturer, ScreenCapturer,
};

pub use crate::network;

/// Failure modes of the macOS system offline translation bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalTranslationError {
    Unavailable,
    Language,
    Pack,
    Failed,
    BadResponse,
    Cancelled,
    Timeout,
}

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
    #[cfg(not(windows))]
    pub use crate::stubs::{
        StubStatusToast as PlatformStatusToast, choose_directory_dialog, choose_save_file_dialog,
        open_url_in_browser, show_warning_alert,
    };
    #[cfg(not(windows))]
    pub use crate::stubs::{
        current_app_bundle_path, current_bundle_short_version, download_file_with_progress,
        fetch_text_url, install_dmg_into_app_bundle, is_update_target_writable,
        schedule_relaunch_app,
    };
    #[cfg(windows)]
    pub use crate::windows::dialogs::{
        PlatformStatusToast, choose_directory_dialog, choose_open_file_dialog,
        choose_save_file_dialog, open_url_in_browser, show_warning_alert,
    };
    #[cfg(windows)]
    pub use crate::windows::update::{
        current_app_bundle_path, download_file_with_progress, fetch_text_url,
        is_update_target_writable, schedule_relaunch_app,
    };
    #[cfg(windows)]
    pub use crate::windows::{
        RecordingFrame, WindowsClipboard as PlatformClipboard,
        WindowsGlobalHotkeys as PlatformGlobalHotkeys, WindowsImeSession as PlatformImeSession,
        WindowsMediaRecorder as PlatformRecorder, WindowsOcrProvider as PlatformOcr,
        WindowsRegionCapturer as PlatformRegionCapturer, WindowsScreenCapturer as PlatformCapturer,
        WindowsScrollFrameOverlay as PlatformScrollFrameOverlay,
        WindowsStatusBar as PlatformStatusBar, configure_capture_overlay_window,
        configure_recording_done_hud, current_bundle_short_version, focus_regular_window,
        has_screen_capture_permission, install_optional_component, open_file_in_default_app,
        open_screen_recording_settings, place_and_configure_pin_window, probe_optional_component,
        show_optional_component_prompt,
    };
}

#[cfg(target_os = "macos")]
pub use crate::macos::window::{FreezeLayer, pointer_location, show_capture_input_window};

#[cfg(windows)]
pub use crate::windows::{FreezeLayer, pointer_location};

#[cfg(not(any(windows, target_os = "macos")))]
pub fn pointer_location(
    _: &schim_core::MonitorTopology,
) -> Option<(DisplayId, schim_core::PointF)> {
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

#[cfg(windows)]
pub use imp::choose_open_file_dialog;
#[cfg(not(windows))]
pub use imp::install_dmg_into_app_bundle;
pub use imp::{
    PlatformCapturer, PlatformClipboard, PlatformGlobalHotkeys, PlatformImeSession, PlatformOcr,
    PlatformRecorder, PlatformRegionCapturer, PlatformScrollFrameOverlay, PlatformStatusBar,
    PlatformStatusToast, RecordingFrame, choose_directory_dialog, choose_save_file_dialog,
    configure_capture_overlay_window, configure_recording_done_hud, current_app_bundle_path,
    current_bundle_short_version, download_file_with_progress, fetch_text_url,
    focus_regular_window, has_screen_capture_permission, install_optional_component,
    is_update_target_writable, open_file_in_default_app, open_screen_recording_settings,
    open_url_in_browser, place_and_configure_pin_window, probe_optional_component,
    schedule_relaunch_app, show_optional_component_prompt, show_warning_alert,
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
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::*;
        let mut tags = Vec::new();
        for lang in unsafe { [GetUserDefaultUILanguage(), GetSystemDefaultUILanguage()] } {
            let mut buf = [0u16; 85];
            let n = unsafe { LCIDToLocaleName(lang.into(), buf.as_mut_ptr(), 85, 0) };
            if n > 1 {
                tags.push(String::from_utf16_lossy(&buf[..n as usize - 1]));
            }
        }
        if !tags.is_empty() {
            return tags;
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
    #[cfg(windows)]
    {
        let ms = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
        if ms > 0 {
            return std::time::Duration::from_millis(ms.clamp(150, 2000).into());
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

/// Runs the OS-native offline translation provider, if this target has one enabled.
pub fn translate_local(
    rows: &[String],
    target: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<String>, LocalTranslationError> {
    #[cfg(all(target_os = "macos", apple_translate))]
    {
        crate::macos::translation::translate_local(rows, target, cancel)
    }
    #[cfg(not(all(target_os = "macos", apple_translate)))]
    {
        let _ = (rows, target, cancel);
        Err(LocalTranslationError::Unavailable)
    }
}

pub(crate) fn translation_curl_for(
    policy: &schim_core::network::NetworkProxy,
    bypass_loopback: bool,
) -> Result<std::process::Command, PalError> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default())
                .join("System32")
                .join("curl.exe"),
        );
        cmd.creation_flags(0x08000000);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = std::process::Command::new("/usr/bin/curl");
    crate::network::configure_curl(&mut cmd, policy)?;
    if bypass_loopback && policy.mode != schim_core::network::ProxyMode::Direct {
        cmd.args(["--noproxy", "localhost,127.0.0.1,::1"]);
    }
    Ok(cmd)
}

/// Launch a translation request with a single policy snapshot.
pub fn translation_curl(
    bypass_loopback: bool,
    data: &str,
) -> Result<std::process::Child, PalError> {
    use std::process::Stdio;
    let mut policy = crate::network::proxy();
    if bypass_loopback {
        policy.mode = schim_core::network::ProxyMode::Direct;
    }
    let mut cmd = translation_curl_for(&policy, bypass_loopback)?;
    cmd.args([
        "-gs",
        "--max-time",
        "35",
        "--max-filesize",
        "4194304",
        "-H",
        "Content-Type: application/json",
        "-w",
        "%{http_code}",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    crate::network::spawn_curl(&mut cmd, &policy, None, data)
}

/// Asks Windows to show its OCR language-pack guidance; other targets have no such prompt.
pub fn prompt_ocr_language() -> Result<(), PalError> {
    #[cfg(windows)]
    {
        crate::windows::prompt_ocr_language()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Verifies a downloaded Windows payload's SHA-256 and removes it on mismatch.
pub fn verify_download(path: &std::path::Path, expected: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        crate::windows::verify_download(path, expected)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, expected);
        Err("download verification is only implemented on Windows".into())
    }
}

/// Stages a verified Windows executable into its target path.
pub fn stage_executable(
    src: &std::path::Path,
    target: &std::path::Path,
    hash: &str,
) -> Result<(), PalError> {
    #[cfg(windows)]
    {
        crate::windows::update::stage_executable(src, target, hash)
    }
    #[cfg(not(windows))]
    {
        let _ = (src, target, hash);
        Err(PalError::UnsupportedPlatform)
    }
}

/// Whether `error` reports the Windows missing OCR language-pack condition.
pub fn is_missing_ocr_pack(error: &PalError) -> bool {
    #[cfg(windows)]
    {
        match error {
            PalError::OcrFailed(reason) => reason.as_str() == crate::windows::MISSING_PACK,
            _ => false,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = error;
        false
    }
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

    #[cfg(windows)]
    {
        let mut t = windows_sys::Win32::Foundation::SYSTEMTIME::default();
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        if t.wYear > 0 {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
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
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn desktop_language_and_clock() {
    let stamp = local_timestamp_now();
    assert_eq!(stamp.len(), 19);
    assert_eq!(&stamp[10..11], " ");
    assert!(!preferred_languages().is_empty());
    assert!((150..=2000).contains(&double_click_interval().as_millis()));
}

#[cfg(all(test, not(windows)))]
#[path = "windows/update_script.rs"]
mod update_script;

pub fn shift_pressed() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSEvent, NSEventModifierFlags};
        Some(NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Shift))
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
        Some(unsafe { GetKeyState(VK_SHIFT as i32) } < 0)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

#[cfg(windows)]
pub use crate::windows::{capture_pan, watch_pan};

#[cfg(test)]
mod platform_isolation_tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn missing_ocr_pack_recognizes_windows_pack_error_only() {
        assert!(is_missing_ocr_pack(&PalError::OcrFailed(
            crate::windows::MISSING_PACK.into()
        )));
        assert!(!is_missing_ocr_pack(&PalError::OcrFailed("other".into())));
        assert!(!is_missing_ocr_pack(&PalError::ClipboardFailed("x".into())));
    }

    #[cfg(not(windows))]
    #[test]
    fn missing_ocr_pack_is_false_off_windows() {
        assert!(!is_missing_ocr_pack(&PalError::OcrFailed(
            "No Windows OCR language pack installed".into()
        )));
        assert!(!is_missing_ocr_pack(&PalError::UnsupportedPlatform));
    }

    #[cfg(not(all(target_os = "macos", apple_translate)))]
    #[test]
    fn translate_local_is_unavailable_without_apple_translate() {
        let rows = vec!["你好".to_string()];
        assert_eq!(
            translate_local(&rows, "en", &std::sync::atomic::AtomicBool::new(false)),
            Err(LocalTranslationError::Unavailable)
        );
    }

    #[test]
    fn translation_curl_keeps_q_first_and_loopback_exemption() {
        use schim_core::network::{NetworkProxy, ProxyMode};
        fn curl_args(cmd: &std::process::Command) -> Vec<String> {
            cmd.get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        }
        fn has_bypass(args: &[String]) -> bool {
            args.windows(2)
                .any(|pair| pair[0] == "--noproxy" && pair[1].as_str() == "localhost,127.0.0.1,::1")
        }

        let system = NetworkProxy::default();
        let args = curl_args(&translation_curl_for(&system, false).unwrap());
        assert_eq!(args[0].as_str(), "-q");
        assert!(!args.iter().any(|a| a.as_str() == "--noproxy"));
        let args = curl_args(&translation_curl_for(&system, true).unwrap());
        assert_eq!(args[0].as_str(), "-q");
        assert!(has_bypass(&args));

        let custom = NetworkProxy::custom("http://127.0.0.1:8080").unwrap();
        let args = curl_args(&translation_curl_for(&custom, false).unwrap());
        assert_eq!(args[0].as_str(), "-q");
        assert!(!has_bypass(&args));
        assert!(!args.iter().any(|a| a.as_str() == "localhost,127.0.0.1,::1"));
        let args = curl_args(&translation_curl_for(&custom, true).unwrap());
        assert_eq!(args[0].as_str(), "-q");
        assert!(has_bypass(&args));

        let mut direct = NetworkProxy::custom("http://127.0.0.1:8080").unwrap();
        direct.mode = ProxyMode::Direct;
        let args = curl_args(&translation_curl_for(&direct, true).unwrap());
        assert_eq!(args[0].as_str(), "-q");
        assert_eq!(args.join(" ").as_str(), "-q --noproxy *");
        assert!(!has_bypass(&args));
    }
}
