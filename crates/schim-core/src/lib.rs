//! Platform-independent core domain models, mixed-DPI geometry, and non-destructive document engine.

pub mod annotation;
pub mod auto_save;
pub mod color;
pub mod components;
pub mod document;
pub mod frame;
pub mod geometry;
pub mod gesture;
pub mod history;
pub mod i18n;
pub mod network;
pub mod ocr;
pub mod privacy;
pub mod recording;
pub mod scroll_stitch;
pub mod settings;
pub mod shortcut;
pub mod translation;
pub mod update;

use thiserror::Error;

pub use annotation::{
    AnnotationNode, ArrowStyle, ControlHandle, ControlHandleKind, FilterMode, FilterRegion, NodeId,
    STROKE_WIDTH_MAX, STROKE_WIDTH_MIN, STROKE_WIDTH_STEPS, StrokeFillStyle, StrokePoint,
    TextStyle, ToolKind, ToolStrokeWidths, WheelStepAccumulator, clamp_stroke_width,
    filter_brush_radius, format_stroke_width, step_stroke_width,
};
pub use auto_save::{
    AUTO_SAVE_PREFIX, AutoSaveCaptureKind, AutoSaveCleanupMode, AutoSaveCleanupReport,
    AutoSaveCleanupScope, AutoSaveDirSummary, AutoSaveEntry, AutoSaveRetention,
    allocate_unique_auto_save_file, compact_stamp_from_local, execute_cleanup,
    find_cleanup_candidates, format_auto_save_filename, is_auto_save_filename, is_expired,
    paths_refer_to_same_dir, retention_cutoff, scan_auto_save_dir, summarize_auto_save_dir,
    validate_writable_directory,
};
pub use color::{ColorFormat, ColorRgba};
pub use components::{
    ComponentDescriptor, ComponentFlow, ComponentPrompt, ComponentPromptAction, ComponentRegistry,
    ComponentStateView, ComponentStatus, ComponentText, validate_install_rel_path,
};
pub use document::{DocId, SchimDocument};
pub use frame::{BaseFrameStore, RgbaFrame};
pub use geometry::{
    DisplayId, LogicalPoint, LogicalRect, LogicalSize, MonitorInfo, MonitorTopology, PhysicalPoint,
    PhysicalRect, PhysicalSize, PointF, RectF, WindowRectInfo,
};
pub use gesture::{ClickButton, ClickTracker, DEFAULT_DOUBLE_CLICK_INTERVAL, DOUBLE_CLICK_SLOP};
pub use history::{DocOp, HistoryStack};
pub use i18n::{Language, Locale};
pub use ocr::{OcrDocument, OcrLine, OcrQuad, OcrWord};
pub use scroll_stitch::{
    DEFAULT_MAX_STITCH_MEMORY_BYTES, MAX_STITCH_HEIGHT, ScrollStitcher, StitchOutcome,
};
pub use settings::{
    COLOR_FORMAT_PRESETS, COLOR_PRESETS, DEFAULT_JPEG_QUALITY, GIF_FPS_PRESETS, GpuPowerPreference,
    JPEG_QUALITY_PRESETS, LOG_MAX_KB_PRESETS, LOG_RETENTION_DAYS, LogEntry, LogLevel,
    MP4_FPS_PRESETS, OcrAccuracy, RecordingFormatPref, STROKE_WIDTH_PRESETS,
    ScreenshotExportOptions, ScreenshotFormat, ScreenshotSaveKind, ScrollCaptureQuality,
    ScrollCaptureRateMode, ScrollCaptureSpeed, SettingsCategory, ThemeMode,
    create_unique_temp_file_in, default_screenshot_filename, ensure_screenshot_extension,
    write_screenshot_bytes,
};
pub use shortcut::{
    HotkeyBinding, MouseGesture, ShortcutConfig, ShortcutError, ShortcutKey, ShortcutModifiers,
    ShortcutSlot,
};
pub use update::{
    AppVersion, AvailableUpdate, GITHUB_FEEDBACK_URL, GITHUB_RELEASES_API_URL,
    GITHUB_RELEASES_PAGE_URL, ManualDownload, PostUpdateRecord, ReleaseAsset, ReleaseCheckResult,
    ReleaseInfo, Sha256, UpdateParseError, UpdateStatus, VersionReleaseNote, collect_release_notes,
    evaluate_releases, extract_localized_release_notes, format_bytes, is_valid_sha256_hex,
    parse_github_releases_json, parse_sha256sums, sha256_file,
};

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("invalid frame buffer length: expected {expected} bytes, got {actual}")]
    InvalidFrameBuffer { expected: usize, actual: usize },
    #[error("compression/decompression error: {0}")]
    Compression(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckFrequency {
    Manual,
    #[default]
    OnLaunch,
    Daily,
    Weekly,
}

impl UpdateCheckFrequency {
    pub const ALL: [Self; 4] = [Self::Manual, Self::OnLaunch, Self::Daily, Self::Weekly];

    /// Minimum elapsed seconds before the next automatic check; `None` for
    /// `Manual`, `Some(0)` for `OnLaunch`.
    pub const fn min_interval_secs(self) -> Option<u64> {
        match self {
            Self::Manual => None,
            Self::OnLaunch => Some(0),
            Self::Daily => Some(24 * 60 * 60),
            Self::Weekly => Some(7 * 24 * 60 * 60),
        }
    }
}
