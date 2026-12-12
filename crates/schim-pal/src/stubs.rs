//! Clean platform stubs for Linux / fallback platforms (`#[cfg(not(target_os = "macos"))]`).

use std::path::{Path, PathBuf};

use raw_window_handle::HasWindowHandle;
use schim_core::{
    DisplayId, LogicalRect, MonitorTopology, OcrDocument, RectF, RgbaFrame, ShortcutConfig,
    ShortcutSlot, TextStyle, WindowRectInfo,
};

use crate::{
    CapturedDisplayFrame, ClipboardProvider, MediaRecorder, OcrHints, OcrProvider, PalError,
    RecordingConfig, RecordingSummary, RegionCapturer, ScreenCapturer, SystemAction,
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
    fn copy_text(&self, _text: &str) -> Result<(), PalError> {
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

    pub fn update_shortcuts(&self, _shortcuts: &ShortcutConfig) {}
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

pub fn choose_directory_dialog(_initial_dir: Option<&Path>) -> Option<PathBuf> {
    None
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
