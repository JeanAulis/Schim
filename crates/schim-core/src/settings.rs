//! Platform-independent settings categories, enum preferences, preset tables, and log entries.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::color::{ColorFormat, ColorRgba};

/// Supported delays in seconds. The first entry preserves immediate capture.
pub const DELAYS: [u8; 4] = [0, 3, 5, 10];

/// Sidebar navigation categories in the Settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SettingsCategory {
    #[default]
    General,
    Capture,
    Recording,
    Shortcuts,
    Translation,
    Proxy,
    Logs,
}

impl SettingsCategory {
    pub const ALL: [Self; 7] = [
        Self::General,
        Self::Capture,
        Self::Recording,
        Self::Shortcuts,
        Self::Translation,
        Self::Proxy,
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
    OpenSettings,
    #[serde(other)]
    Unknown,
}
impl MenuBarClick {
    pub const ALL: [Self; 5] = [
        Self::Capture,
        Self::QuickOcr,
        Self::Record,
        Self::Disabled,
        Self::OpenSettings,
    ];
    pub fn label(self) -> &'static str {
        let t = crate::i18n::t();
        match self {
            Self::Capture | Self::Unknown => t.click_capture,
            Self::QuickOcr => t.tray_ocr,
            Self::Record => t.click_record,
            Self::OpenSettings => t.click_open_settings,
            Self::Disabled => t.opt_disabled,
        }
    }
}

/// Color theme for Settings and floating controls.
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

    /// File extensions accepted by native Save As panels for this format.
    pub const fn allowed_extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
        }
    }
}

/// Capture workflow kind used to build consistent default screenshot filenames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenshotSaveKind {
    Standard,
    Long,
    Pin,
}

/// Builds the default screenshot filename following Schim's naming convention.
pub fn default_screenshot_filename(
    kind: ScreenshotSaveKind,
    timestamp: u128,
    format: ScreenshotFormat,
) -> String {
    let ext = format.extension();
    match kind {
        ScreenshotSaveKind::Standard => format!("Schim_{timestamp}.{ext}"),
        ScreenshotSaveKind::Long => format!("Schim_long_{timestamp}.{ext}"),
        ScreenshotSaveKind::Pin => format!("Schim_Pin_{timestamp}.{ext}"),
    }
}

/// Ensures a Save As destination path carries a file extension matching `format`:
/// - keeps an existing extension when it matches `format.allowed_extensions()` (case-insensitively),
/// - replaces a mismatched known screenshot extension (e.g. `.png` when exporting JPEG) with
///   `format.extension()`,
/// - appends `.{format.extension()}` when the extension is missing or non-image (e.g. `v1.0`,
///   `demo.tick`).
pub fn ensure_screenshot_extension(path: &Path, format: ScreenshotFormat) -> PathBuf {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if format
            .allowed_extensions()
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        {
            return path.to_path_buf();
        }
        let is_other_screenshot_ext = ScreenshotFormat::ALL.iter().any(|other| {
            *other != format
                && other
                    .allowed_extensions()
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        });
        if is_other_screenshot_ext {
            return path.with_extension(format.extension());
        }
    }
    let mut os = path.as_os_str().to_os_string();
    os.push(".");
    os.push(format.extension());
    PathBuf::from(os)
}

/// Creates a unique temporary file inside `dir` using `File::create_new` so callers can stage
/// writes atomically and rename into place without truncating or deleting an existing target.
pub fn create_unique_temp_file_in(dir: &Path, prefix: &str) -> io::Result<(PathBuf, File)> {
    static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let base_dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    for _ in 0..64 {
        let seq = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_path = base_dir.join(format!("{prefix}_{pid}_{seq}_{nanos}.tmp"));
        match File::create_new(&tmp_path) {
            Ok(file) => return Ok((tmp_path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "failed to allocate unique temporary file",
    ))
}

/// Atomically writes encoded screenshot bytes to `path` via a same-directory temporary file,
/// syncing to disk before renaming so a failed write never truncates or deletes an existing file.
pub fn write_screenshot_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if path.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "destination path is a directory",
        ));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if parent != Path::new(".") {
        fs::create_dir_all(parent)?;
    }
    let (tmp_path, mut file) = create_unique_temp_file_in(parent, ".schim_shot")?;
    let write_res = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.flush()?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_screenshot_filenames_follow_existing_naming_rules() {
        assert_eq!(
            default_screenshot_filename(
                ScreenshotSaveKind::Standard,
                1_700_000_000,
                ScreenshotFormat::Png,
            ),
            "Schim_1700000000.png"
        );
        assert_eq!(
            default_screenshot_filename(
                ScreenshotSaveKind::Standard,
                1_700_000_000,
                ScreenshotFormat::Jpeg,
            ),
            "Schim_1700000000.jpg"
        );
        assert_eq!(
            default_screenshot_filename(
                ScreenshotSaveKind::Long,
                1_700_000_000_123_456_789,
                ScreenshotFormat::Png,
            ),
            "Schim_long_1700000000123456789.png"
        );
        assert_eq!(
            default_screenshot_filename(
                ScreenshotSaveKind::Pin,
                1_700_000_000,
                ScreenshotFormat::Jpeg,
            ),
            "Schim_Pin_1700000000.jpg"
        );
    }

    #[test]
    fn ensure_screenshot_extension_validates_and_normalizes_extensions() {
        // Missing extension appends the format's canonical extension.
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/v1.0/my_shot"), ScreenshotFormat::Png),
            PathBuf::from("/tmp/v1.0/my_shot.png")
        );
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/my_shot"), ScreenshotFormat::Jpeg),
            PathBuf::from("/tmp/my_shot.jpg")
        );
        // Matching extensions (case-insensitive) are preserved verbatim.
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/my_shot.JPG"), ScreenshotFormat::Jpeg),
            PathBuf::from("/tmp/my_shot.JPG")
        );
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/my_shot.jpeg"), ScreenshotFormat::Jpeg),
            PathBuf::from("/tmp/my_shot.jpeg")
        );
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/my_shot.PNG"), ScreenshotFormat::Png),
            PathBuf::from("/tmp/my_shot.PNG")
        );
        // Mismatched screenshot extensions are replaced to match the actual encoded format.
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/demo.png"), ScreenshotFormat::Jpeg),
            PathBuf::from("/tmp/demo.jpg")
        );
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/demo.jpg"), ScreenshotFormat::Png),
            PathBuf::from("/tmp/demo.png")
        );
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/demo.JPEG"), ScreenshotFormat::Png),
            PathBuf::from("/tmp/demo.png")
        );
        // Unknown/arbitrary dotted suffixes append the matching extension instead of writing a mismatched file.
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/release.2026"), ScreenshotFormat::Png),
            PathBuf::from("/tmp/release.2026.png")
        );
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/demo.tick"), ScreenshotFormat::Png),
            PathBuf::from("/tmp/demo.tick.png")
        );
        assert_eq!(
            ensure_screenshot_extension(Path::new("/tmp/demo.tick"), ScreenshotFormat::Jpeg),
            PathBuf::from("/tmp/demo.tick.jpg")
        );
    }

    #[test]
    fn write_screenshot_bytes_creates_parents_overwrites_atomically_and_preserves_on_failure() {
        let dir = std::env::temp_dir().join(format!(
            "schim_save_as_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let path = dir.join("nested").join("shot.png");
        write_screenshot_bytes(&path, b"first").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        write_screenshot_bytes(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        // No leftover temporary files remain in the target directory.
        let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1);
        // Writing onto a directory path fails cleanly without removing the directory.
        assert!(write_screenshot_bytes(&dir, b"fail").is_err());
        assert!(dir.is_dir());
        assert_eq!(fs::read(&path).unwrap(), b"second");
        let _ = fs::remove_dir_all(&dir);
    }
}
