//! Platform Abstraction Layer (PAL) defining cross-platform OS contracts
//! and native macOS and Windows implementations (other targets fall back to stubs).

pub mod credentials;
pub mod network;
pub mod paths;
pub mod platform;
pub mod stubs;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(windows)]
pub mod windows;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use schim_core::{DisplayId, LogicalRect, MonitorTopology, OcrDocument, RgbaFrame, WindowRectInfo};
use thiserror::Error;

/// Unified error type returned by all platform abstraction providers.
#[derive(Debug, Error)]
pub enum PalError {
    #[error("platform capability is not supported on this OS yet")]
    UnsupportedPlatform,
    #[error("missing OS permission: {0}")]
    PermissionDenied(&'static str),
    #[error("capture failed: {0}")]
    CaptureFailed(String),
    #[error("window operation failed: {0}")]
    WindowFailed(String),
    #[error("clipboard operation failed: {0}")]
    ClipboardFailed(String),
    #[error("hotkey registration failed: {0}")]
    HotkeyFailed(String),
    #[error("ocr failed: {0}")]
    OcrFailed(String),
    #[error("recording failed: {0}")]
    RecordingFailed(String),
    #[error("{}", schim_core::i18n::t().proxy_password_missing)]
    ProxyPasswordMissing,
    #[error("update failed: {0}")]
    UpdateFailed(String),
    #[error("optional component operation failed: {0}")]
    ComponentFailed(String),
}

/// Captured display pixel snapshot bound to a display ID.
#[derive(Debug, Clone)]
pub struct CapturedDisplayFrame {
    pub display_id: DisplayId,
    pub frame: Arc<RgbaFrame>,
}

/// Per-shot options for screen capture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureOptions {
    /// Whether to include the OS mouse cursor in captured display frames.
    pub show_cursor: bool,
}

/// Shared monotonic origin for one interactive capture, including both displays.
#[derive(Clone, Copy, Debug)]
pub struct CaptureTrace {
    pub id: u64,
    pub started: std::time::Instant,
}

impl CaptureTrace {
    pub fn elapsed_us(self) -> u64 {
        self.started.elapsed().as_micros() as u64
    }
}

/// An immutable snapshot for native display before editor pixels are ready.
#[derive(Debug)]
pub struct CapturePreview {
    pub display: DisplayId,
    pub callback_us: u64,
    #[cfg(windows)]
    pub frame: Arc<RgbaFrame>,
    #[cfg(target_os = "macos")]
    pub image: objc2_core_foundation::CFRetained<objc2_core_graphics::CGImage>,
}

pub struct CaptureFeedback<'a> {
    pub priority: Option<DisplayId>,
    pub preview: &'a (dyn Fn(CapturePreview) + Sync),
}

/// Cross-platform screen capture & window geometry inspection contract.
pub trait ScreenCapturer: Send + Sync {
    fn displays(&self) -> Result<MonitorTopology, PalError>;
    fn capture_all_displays(&self) -> Result<Vec<CapturedDisplayFrame>, PalError>;
    fn capture_displays(
        &self,
        _topology: &MonitorTopology,
    ) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        self.capture_all_displays()
    }
    fn capture_displays_with_options(
        &self,
        topology: &MonitorTopology,
        _options: CaptureOptions,
    ) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        self.capture_displays(topology)
    }
    /// Capture behind the temporary input windows. Only allow application-wide
    /// exclusion when there are no pins or other Schim windows to preserve.
    /// Backends without overlay support fall back to their regular capture.
    fn capture_behind_overlays(
        &self,
        topology: &MonitorTopology,
        _window_ids: &[u32],
        _exclude_app: bool,
        options: CaptureOptions,
        _trace: CaptureTrace,
        _feedback: Option<&CaptureFeedback<'_>>,
    ) -> Result<Vec<CapturedDisplayFrame>, PalError> {
        self.capture_displays_with_options(topology, options)
    }
    fn window_hierarchy(&self) -> Result<Vec<WindowRectInfo>, PalError>;
}

/// Reusable low-overhead capturer locked onto a single logical region of one display,
/// excluding Schim's own overlay/HUD windows. Used by scrolling ("long") screenshots so
/// repeated captures never allocate full-display buffers.
pub trait RegionCapturer: Send {
    fn capture_frame(&self) -> Result<RgbaFrame, PalError>;
    fn dimensions(&self) -> (u32, u32);
    fn scale_factor(&self) -> f32;
}

/// Cross-platform clipboard contract.
pub trait ClipboardProvider: Send + Sync {
    /// Backend change counter, used to avoid replacing newer clipboard contents.
    fn change_count(&self) -> Option<isize> {
        None
    }
    /// Reads the clipboard's plain-text contents, if any.
    fn read_text(&self) -> Option<String>;
    fn copy_text(&self, text: &str) -> Result<(), PalError>;
    fn copy_file_url(&self, path: &Path) -> Result<(), PalError>;
    fn copy_png_bytes(&self, png_bytes: &[u8]) -> Result<(), PalError>;
    fn copy_rgba_frame(&self, frame: &RgbaFrame) -> Result<(), PalError>;
}

/// Cross-platform OCR hints.
#[derive(Debug, Clone)]
pub struct OcrHints {
    pub language_codes: Vec<String>,
    pub accurate: bool,
}

impl Default for OcrHints {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            language_codes: Vec::new(),
            #[cfg(not(windows))]
            language_codes: vec!["zh-Hans".into(), "zh-Hant".into(), "en-US".into()],
            accurate: true,
        }
    }
}

/// Cross-platform OCR engine contract.
pub trait OcrProvider: Send + Sync {
    fn recognize(&self, frame: &RgbaFrame, hints: &OcrHints) -> Result<OcrDocument, PalError>;
}

/// Supported screen recording container formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecordingFormat {
    #[default]
    Mp4,
    Gif,
}

/// Cross-platform hardware media recording configuration.
#[derive(Debug, Clone)]
pub struct RecordingConfig {
    pub display_id: DisplayId,
    /// Optional crop region in display-local logical coordinates (`None` = full display).
    pub region_logical: Option<LogicalRect>,
    pub format: RecordingFormat,
    pub output_path: PathBuf,
    pub mp4: schim_core::recording::Mp4Settings,
    pub fps: u32,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    pub excluded_window_ids: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct RecordingSummary {
    pub output_path: PathBuf,
    pub duration_ms: u64,
    pub frame_count: u64,
}

pub trait MediaRecorder: Send {
    fn start(&mut self, config: RecordingConfig) -> Result<(), PalError>;
    fn pause(&mut self) -> Result<(), PalError>;
    fn resume(&mut self) -> Result<(), PalError>;
    fn stop(self: Box<Self>) -> Result<RecordingSummary, PalError>;
}

/// Short-lived input while a macOS snapshot is still owned by the source app.
#[cfg(target_os = "macos")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureStartup {
    Cancel,
    Confirm,
    ForegroundChanged,
}

/// Global user intent triggered from OS hotkeys or menubar tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAction {
    #[cfg(target_os = "macos")]
    CaptureStartup(u32, CaptureStartup),
    StartCapture,
    StartOcrCapture,
    StartTranslation,
    StartRecording,
    StopRecording,
    UnlockAllPins,
    ToggleCaptureCursor,
    CloseAllPins,
    OpenShortcutSettings,
    ReloadConfig,
    OpenPreferencesHint,
    CheckForUpdates,
    Quit,
}
