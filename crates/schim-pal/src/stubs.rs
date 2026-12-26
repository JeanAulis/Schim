//! Fallback providers for unsupported targets and individual Windows capabilities.

use std::path::{Path, PathBuf};

use raw_window_handle::HasWindowHandle;
use schim_core::{
    ComponentPrompt, ComponentPromptAction, DisplayId, LogicalRect, MonitorTopology, OcrDocument,
    RectF, RgbaFrame, ShortcutConfig, ShortcutSlot, TextStyle, WindowRectInfo,
};

use crate::{
    CaptureOptions, CapturedDisplayFrame, ClipboardProvider, MediaRecorder, OcrHints, OcrProvider,
    PalError, RecordingConfig, RecordingSummary, RegionCapturer, ScreenCapturer, SystemAction,
};

#[derive(Debug, Default)]
pub struct StubPlatform;

impl StubPlatform {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenCapturer for StubPlatform {
    fn displays(&self) -> Result<MonitorTopology, PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn capture_all_displays(&self) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn capture_displays_with_options(
        &self,
        _topology: &MonitorTopology,
        _options: CaptureOptions,
    ) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn window_hierarchy(&self) -> Result<Vec<WindowRectInfo>, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

pub struct StubRegionCapturer;

impl StubRegionCapturer {
    pub fn open(_display_id: DisplayId, _region_logical: LogicalRect) -> Result<Self, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

impl RegionCapturer for StubRegionCapturer {
    fn capture_frame(&self) -> Result<RgbaFrame, PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn dimensions(&self) -> (u32, u32) {
        (0, 0)
    }

    fn scale_factor(&self) -> f32 {
        1.0
    }
}

impl ClipboardProvider for StubPlatform {
    fn read_text(&self) -> Option<String> {
        None
    }

    fn copy_text(&self, _text: &str) -> Result<(), PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    fn copy_file_url(&self, _path: &Path) -> Result<(), PalError> {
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

pub struct StubGlobalHotkeys;

impl StubGlobalHotkeys {
    pub fn register_with_config<F>(
        _config: &ShortcutConfig,
        _on_action: F,
    ) -> Result<(Self, Vec<ShortcutSlot>), PalError>
    where
        F: Fn(SystemAction) + Send + Sync + 'static,
    {
        Err(PalError::UnsupportedPlatform)
    }

    pub fn reload(&mut self, _config: &ShortcutConfig) -> Vec<ShortcutSlot> {
        Vec::new()
    }
}

pub struct StubStatusBar;

impl StubStatusBar {
    pub fn new<F>(_shortcuts: &ShortcutConfig, _on_action: F) -> Result<Self, PalError>
    where
        F: Fn(SystemAction) + 'static,
    {
        Err(PalError::UnsupportedPlatform)
    }

    pub fn set_capture_cursor(&self, _enabled: bool) {}
    pub fn set_has_pins(&self, _has_pins: bool) {}
    pub fn set_recording(&self, _recording: bool, _binding: &schim_core::HotkeyBinding) {}
    pub fn set_menu_bar_click(&self, _click: schim_core::settings::MenuBarClick) {}
    pub fn update_shortcuts(&self, _shortcuts: &ShortcutConfig) {}

    pub fn set_update_available(&mut self, _version: Option<&str>) {}
}

pub struct StubImeSession {
    text: String,
}

impl StubImeSession {
    pub fn attach(
        _window: &impl HasWindowHandle,
        _view_rect: RectF,
        _initial_text: &str,
        _style: &TextStyle,
    ) -> Result<Self, PalError> {
        Err(PalError::UnsupportedPlatform)
    }

    pub fn finish_and_detach(self) -> String {
        self.text
    }
}

pub fn configure_capture_overlay_window(
    _window: &impl HasWindowHandle,
    _logical_rect: Option<LogicalRect>,
) -> Result<(), PalError> {
    Ok(())
}

pub fn configure_recording_done_hud(
    _window: &impl HasWindowHandle,
    _rect: LogicalRect,
) -> Result<(), PalError> {
    Ok(())
}

pub fn place_and_configure_pin_window(
    _window: &impl HasWindowHandle,
    _initial_rect: Option<LogicalRect>,
    _has_shadow: bool,
    _mouse_passthrough: bool,
    _opacity: f64,
) -> Result<(), PalError> {
    Ok(())
}

pub fn focus_regular_window(_window: &impl HasWindowHandle) -> Result<(), PalError> {
    Ok(())
}

pub fn open_file_in_default_app(_path: &Path) {}

pub fn open_url_in_browser(_url: &str) -> bool {
    false
}

pub fn choose_directory_dialog(_initial_dir: Option<&Path>) -> Option<PathBuf> {
    None
}

pub fn choose_save_file_dialog(
    _initial_dir: Option<&Path>,
    _default_name: &str,
    _allowed_extensions: &[&str],
) -> Option<PathBuf> {
    None
}

pub fn show_warning_alert(_title: &str, _message: &str) {}

pub struct StubStatusToast;

impl StubStatusToast {
    pub fn show(_message: &str, _is_error: bool) -> Result<Self, PalError> {
        Ok(Self)
    }
}

pub fn has_screen_capture_permission() -> bool {
    true
}

pub fn open_screen_recording_settings() {}

pub struct StubScrollFrameOverlay;

impl StubScrollFrameOverlay {
    pub fn open(_global_rect: LogicalRect) -> Result<Self, PalError> {
        Ok(Self)
    }

    pub fn set_warning(&self, _warning: bool) {}
}

pub fn current_app_bundle_path() -> Option<PathBuf> {
    None
}

pub fn current_bundle_short_version() -> Option<String> {
    None
}

pub fn is_update_target_writable(_app_bundle: &Path) -> bool {
    false
}

pub fn fetch_text_url(_url: &str, _user_agent: &str, _max_secs: u32) -> Result<String, PalError> {
    Err(PalError::UnsupportedPlatform)
}

pub fn download_file_with_progress(
    _url: &str,
    _dest_path: &Path,
    _user_agent: &str,
    _total_bytes: u64,
    _cancel: &std::sync::atomic::AtomicBool,
    _on_progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    Err(PalError::UnsupportedPlatform)
}

pub fn install_dmg_into_app_bundle(
    _dmg_path: &Path,
    _work_dir: &Path,
    _target_app: &Path,
) -> Result<(), PalError> {
    Err(PalError::UnsupportedPlatform)
}

pub fn schedule_relaunch_app(_app_bundle: &Path) -> Result<(), PalError> {
    Err(PalError::UnsupportedPlatform)
}

pub fn probe_optional_component(_install_rel_path: &str) -> Result<bool, PalError> {
    Err(PalError::UnsupportedPlatform)
}

pub fn install_optional_component(
    _url: &str,
    _install_rel_path: &str,
    _expected_sha256: &str,
    _expected_bytes: u64,
    _user_agent: &str,
    _cancel: &std::sync::atomic::AtomicBool,
    _on_progress: &dyn Fn(u64, u64),
) -> Result<bool, PalError> {
    Err(PalError::UnsupportedPlatform)
}

pub fn show_optional_component_prompt(
    _prompt: &ComponentPrompt,
) -> Result<ComponentPromptAction, PalError> {
    Err(PalError::UnsupportedPlatform)
}

pub struct RecordingFrame;
impl RecordingFrame {
    pub fn open(_: DisplayId, _: Option<LogicalRect>) -> Result<Self, PalError> {
        Ok(Self)
    }
    pub fn set_paused(&self, _: bool) {}
    pub fn refresh(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_clipboard_read_text_returns_none() {
        assert_eq!(StubPlatform::new().read_text(), None);
    }
}
