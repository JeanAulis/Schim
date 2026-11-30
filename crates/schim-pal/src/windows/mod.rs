//! Windows Platform Abstraction Layer (PAL) implementation skeleton (`feat/Windows`).
//!
//! All signatures mirror `macos` and `stubs` so `schim-app`, `schim-render`, and `schim-core`
//! compile cleanly across platforms without OS-specific conditional logic.

use std::path::Path;

use raw_window_handle::HasWindowHandle;
use schim_core::{
    LogicalRect, MonitorTopology, OcrDocument, RgbaFrame, ShortcutConfig, ShortcutSlot,
    TextStyle, WindowRectInfo,
};

use crate::{
    CapturedDisplayFrame, ClipboardProvider, MediaRecorder, OcrHints, OcrProvider, PalError,
    RecordingConfig, RecordingSummary, ScreenCapturer, SystemAction,
};

#[derive(Debug, Default)]
pub struct WindowsScreenCapturer;

impl WindowsScreenCapturer {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenCapturer for WindowsScreenCapturer {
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

#[derive(Debug, Default)]
pub struct WindowsClipboard;

impl WindowsClipboard {
    pub fn new() -> Self {
        Self
    }
}

impl ClipboardProvider for WindowsClipboard {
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

#[derive(Debug, Default)]
pub struct WindowsOcrProvider;

impl WindowsOcrProvider {
    pub fn new() -> Self {
        Self
    }
}

impl OcrProvider for WindowsOcrProvider {
    fn recognize(&self, _frame: &RgbaFrame, _hints: &OcrHints) -> Result<OcrDocument, PalError> {
        Err(PalError::UnsupportedPlatform)
    }
}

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

/// Win32 `RegisterHotKey` manager placeholder (implemented on `feat/Windows`).
pub struct WindowsGlobalHotkeys;

impl WindowsGlobalHotkeys {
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

/// Windows system tray (`Shell_NotifyIconW`) placeholder (implemented on `feat/Windows`).
pub struct WindowsStatusBar;

impl WindowsStatusBar {
    pub fn new<F>(_shortcuts: &ShortcutConfig, _on_action: F) -> Result<Self, PalError>
    where
        F: Fn(SystemAction) + 'static,
    {
        Err(PalError::UnsupportedPlatform)
    }

    pub fn update_shortcuts(&self, _shortcuts: &ShortcutConfig) {}
}

/// Windows native CJK IME composition window helper placeholder (implemented on `feat/Windows`).
pub struct WindowsImeSession {
    text: String,
}

impl WindowsImeSession {
    pub fn attach(
        _window: &impl HasWindowHandle,
        _view_rect: schim_core::RectF,
        initial_text: &str,
        _style: &TextStyle,
    ) -> Result<Self, PalError> {
        let _ = initial_text;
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

pub fn open_file_in_default_app(path: &Path) {
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", ""])
        .arg(path)
        .spawn();
}

pub fn has_screen_capture_permission() -> bool {
    true
}

pub fn open_screen_recording_settings() {}
