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

/// Output quality tier for scrolling ("long") screenshots.
///
/// Balances output clarity against file size and RAM:
/// - [`Self::Original`] (default): 100% native physical Retina resolution (no downsampling),
///   highest sharpness, larger files, 128 MiB compressed stitch buffer cap.
/// - [`Self::Balanced`]: 75% linear resolution (~56% pixels) with area-box downsampling,
///   ~40–50% smaller files, 96 MiB compressed stitch buffer cap.
/// - [`Self::Compact`]: 50% linear resolution (25% pixels; 1× logical on 2× Retina),
///   smallest files, 64 MiB compressed stitch buffer cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum ScrollCaptureQuality {
    #[default]
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "balanced")]
    Balanced,
    #[serde(rename = "compact")]
    Compact,
    #[serde(other)]
    Unknown,
}

impl ScrollCaptureQuality {
    pub const ALL: [Self; 3] = [Self::Original, Self::Balanced, Self::Compact];

    /// Resolves any unrecognized config value back to the crisp default (`Original`).
    pub const fn normalized(self) -> Self {
        match self {
            Self::Unknown => Self::Original,
            other => other,
        }
    }

    /// Exact integer `(numerator, denominator)` linear scaling ratio applied on export.
    pub const fn scale_ratio(self) -> (u32, u32) {
        match self.normalized() {
            Self::Original | Self::Unknown => (1, 1),
            Self::Balanced => (3, 4),
            Self::Compact => (1, 2),
        }
    }

    /// Computes target output `(width, height)` for a stitched native pixel size.
    pub const fn scaled_dimensions(self, width: u32, height: u32) -> (u32, u32) {
        if width == 0 || height == 0 {
            return (0, 0);
        }
        let (num, den) = self.scale_ratio();
        if num == den {
            return (width, height);
        }
        let scaled_w = ((width as u64 * num as u64 + (den as u64 / 2)) / den as u64) as u32;
        let scaled_h = ((height as u64 * num as u64 + (den as u64 / 2)) / den as u64) as u32;
        let out_w = if scaled_w == 0 { 1 } else { scaled_w };
        let out_h = if scaled_h == 0 { 1 } else { scaled_h };
        (out_w, out_h)
    }

    /// Output DPI scale factor matching the downscaled pixel density so Retina viewers
    /// display all tiers at the same logical reading size.
    pub fn effective_scale_factor(self, native_scale: f32) -> f32 {
        let (num, den) = self.scale_ratio();
        (native_scale.max(0.1) * (num as f32 / den as f32)).max(0.1)
    }

    /// Coordinates long-screenshot quality with the user's configured JPEG quality (`1..=100`).
    pub const fn effective_jpeg_quality(self, base_quality: u8) -> u8 {
        let base = if base_quality < 1 {
            1
        } else if base_quality > 100 {
            100
        } else {
            base_quality
        };
        match self.normalized() {
            Self::Original | Self::Unknown => base,
            Self::Balanced => {
                let scaled = ((base as u16 * 90 + 50) / 100) as u8;
                if base >= 55 && scaled < 55 {
                    55
                } else if scaled < 1 {
                    1
                } else {
                    scaled
                }
            }
            Self::Compact => {
                let scaled = ((base as u16 * 80 + 50) / 100) as u8;
                if base >= 45 && scaled < 45 {
                    45
                } else if scaled < 1 {
                    1
                } else {
                    scaled
                }
            }
        }
    }

    /// Whether JPEG export should disable chroma subsampling (4:4:4) for crisp UI text.
    pub const fn use_jpeg_444(self, effective_jpeg_quality: u8) -> bool {
        matches!(self.normalized(), Self::Original) && effective_jpeg_quality >= 85
    }

    /// Maximum heap bytes allowed for compressed strips and buffers during scrolling capture.
    pub const fn max_stitch_memory_bytes(self) -> usize {
        match self.normalized() {
            Self::Original | Self::Unknown => 128 * 1024 * 1024,
            Self::Balanced => 96 * 1024 * 1024,
            Self::Compact => 64 * 1024 * 1024,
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
