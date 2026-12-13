//! Platform-independent settings categories, enum preferences, preset tables, and log entries.

use serde::{Deserialize, Serialize};

use crate::color::{ColorFormat, ColorRgba};

/// Sidebar navigation categories in the Settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SettingsCategory {
    #[default]
    General,
    Capture,
    Recording,
    Shortcuts,
    Logs,
}

impl SettingsCategory {
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::Capture,
        Self::Recording,
        Self::Shortcuts,
        Self::Logs,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuBarClick {
    #[default]
    Capture,
    QuickOcr,
    Record,
    Disabled,
    #[serde(other)]
    Unknown,
}
impl MenuBarClick {
    pub const ALL: [Self; 4] = [Self::Capture, Self::QuickOcr, Self::Record, Self::Disabled];
    pub fn label(self) -> &'static str {
        let t = crate::i18n::t();
        match self {
            Self::Capture | Self::Unknown => t.click_capture,
            Self::QuickOcr => t.tray_ocr,
            Self::Record => t.click_record,
            Self::Disabled => t.opt_disabled,
        }
    }
}

/// Color theme preference for the Settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "light")]
    Light,
    #[serde(rename = "dark")]
    Dark,
}

impl ThemeMode {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
}

/// GPU adapter power preference for `wgpu` initialization (requires restart).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum GpuPowerPreference {
    #[default]
    #[serde(rename = "high-performance")]
    HighPerformance,
    #[serde(rename = "low-power")]
    LowPower,
}

impl GpuPowerPreference {
    pub const ALL: [Self; 2] = [Self::HighPerformance, Self::LowPower];
}

/// macOS Vision OCR recognition accuracy mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum OcrAccuracy {
    #[default]
    #[serde(rename = "accurate")]
    Accurate,
    #[serde(rename = "fast")]
    Fast,
}

impl OcrAccuracy {
    pub const ALL: [Self; 2] = [Self::Accurate, Self::Fast];

    pub const fn is_accurate(self) -> bool {
        matches!(self, Self::Accurate)
    }
}

/// How scrolling ("long") screenshot capture adjusts its frame-polling interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ScrollCaptureRateMode {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "manual")]
    Manual,
}

impl ScrollCaptureRateMode {
    pub const ALL: [Self; 2] = [Self::Auto, Self::Manual];
}

/// Three manual capture-frequency tiers for scrolling ("long") screenshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ScrollCaptureSpeed {
    #[serde(rename = "low")]
    Low,
    #[default]
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "high")]
    High,
}

impl ScrollCaptureSpeed {
    pub const ALL: [Self; 3] = [Self::Low, Self::Standard, Self::High];

    /// Polling interval in milliseconds for this manual tier.
    pub const fn interval_ms(self) -> u64 {
        match self {
            Self::Low => 220,
            Self::Standard => 140,
            Self::High => 80,
        }
    }
}

/// File export format for saved screenshots (clipboard copy always stays lossless PNG).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ScreenshotFormat {
    #[default]
    #[serde(rename = "png")]
    Png,
    #[serde(rename = "jpeg")]
    Jpeg,
}

impl ScreenshotFormat {
    pub const ALL: [Self; 2] = [Self::Png, Self::Jpeg];

    /// Canonical file extension (without leading dot).
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

/// Default JPEG quality (1–100) for saved screenshots.
pub const DEFAULT_JPEG_QUALITY: u8 = 90;

/// Preset JPEG quality choices exposed in Settings.
pub const JPEG_QUALITY_PRESETS: [u8; 6] = [60, 75, 85, 90, 95, 100];

/// Export format and quality used when writing screenshots to disk or drag-exporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenshotExportOptions {
    pub format: ScreenshotFormat,
    /// JPEG quality clamped to `1..=100` (ignored when `format == ScreenshotFormat::Png`).
    pub jpeg_quality: u8,
}

impl Default for ScreenshotExportOptions {
    fn default() -> Self {
        Self {
            format: ScreenshotFormat::Png,
            jpeg_quality: DEFAULT_JPEG_QUALITY,
        }
    }
}

impl ScreenshotExportOptions {
    pub const fn new(format: ScreenshotFormat, jpeg_quality: u8) -> Self {
        Self {
            format,
            jpeg_quality: if jpeg_quality < 1 {
                1
            } else if jpeg_quality > 100 {
                100
            } else {
                jpeg_quality
            },
        }
    }
}

/// Default recording format preference persisted in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum RecordingFormatPref {
    #[default]
    #[serde(rename = "mp4")]
    Mp4,
    #[serde(rename = "gif")]
    Gif,
}

impl RecordingFormatPref {
    pub const ALL: [Self; 2] = [Self::Mp4, Self::Gif];
}

/// Runtime logging verbosity level.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum LogLevel {
    #[serde(rename = "off")]
    Off = 0,
    #[serde(rename = "error")]
    Error = 1,
    #[serde(rename = "warn")]
    Warn = 2,
    #[default]
    #[serde(rename = "info")]
    Info = 3,
    #[serde(rename = "debug")]
    Debug = 4,
}

impl LogLevel {
    pub const ALL: [Self; 5] = [Self::Off, Self::Error, Self::Warn, Self::Info, Self::Debug];

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Off,
            1 => Self::Error,
            2 => Self::Warn,
            4 => Self::Debug,
            _ => Self::Info,
        }
    }

    pub const fn short_badge(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Error => "ERR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DBG",
        }
    }
}

/// Bounded in-memory log entry displayed in the Settings Logs viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub target: String,
    pub message: String,
}

pub const COLOR_PRESETS: [ColorRgba; 8] = [
    ColorRgba::RED,
    ColorRgba::ORANGE,
    ColorRgba::YELLOW,
    ColorRgba::GREEN,
    ColorRgba::BLUE,
    ColorRgba::PURPLE,
    ColorRgba::WHITE,
    ColorRgba::BLACK,
];

pub const STROKE_WIDTH_PRESETS: [f32; 4] = [1.5, 3.0, 5.0, 8.0];

pub const COLOR_FORMAT_PRESETS: [ColorFormat; 4] = [
    ColorFormat::Hex,
    ColorFormat::Rgb,
    ColorFormat::Hsl,
    ColorFormat::Oklch,
];

pub const MP4_FPS_PRESETS: [u32; 3] = [60, 30, 24];

pub const GIF_FPS_PRESETS: [u32; 3] = [10, 15, 20];

pub const LOG_RETENTION_DAYS: [u32; 5] = [1, 3, 7, 14, 30];
pub const LOG_MAX_KB_PRESETS: [u32; 4] = [256, 512, 1024, 2048];
