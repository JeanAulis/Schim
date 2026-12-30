//! MP4 settings and recording-completion clipboard helpers shared across crates.
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::LogicalRect;

/// Default setting for automatically copying finished recordings to the clipboard.
pub const DEFAULT_COPY_RECORDING_TO_CLIPBOARD: bool = true;

/// Status shown on the post-recording completion bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingClipboardState {
    Saved,
    /// Copying was enabled, but newer clipboard contents or a newer job won.
    CopySkipped,
    SavedAndCopied,
    Copied,
    CopyFailed,
}

/// Validates and normalizes a local file path before writing its file URL to the clipboard.
///
/// Relative paths are resolved against `cwd`, `.` segments are stripped without touching disk,
/// and empty or NUL-containing paths are rejected.
pub fn resolve_clipboard_file_path(path: &Path, cwd: &Path) -> Result<PathBuf, &'static str> {
    if path.as_os_str().is_empty() {
        return Err("empty file path");
    }
    if path.to_string_lossy().contains('\0') {
        return Err("file path contains NUL byte");
    }
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        if cwd.as_os_str().is_empty() {
            return Err("cannot resolve relative file path without working directory");
        }
        cwd.join(path)
    };
    let mut normalized = PathBuf::new();
    for comp in joined.components() {
        if comp != Component::CurDir {
            normalized.push(comp);
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err("empty file path");
    }
    Ok(normalized)
}

/// Decides whether a finalized recording should automatically be copied to the clipboard.
///
/// Respects user preference, skips superseded background jobs, and avoids overwriting
/// clipboard contents that changed while the recording was finalizing.
pub const fn should_copy_recording_on_finish(
    enabled: bool,
    is_latest: bool,
    current_change_count: Option<isize>,
    original_change_count: Option<isize>,
) -> bool {
    if !enabled || !is_latest {
        return false;
    }
    match (current_change_count, original_change_count) {
        (Some(cur), Some(orig)) => cur == orig,
        (None, None) => true,
        _ => false,
    }
}

/// Clamps the post-recording completion bar inside `bounds` with an 8 pt inset.
pub fn recording_done_hud_origin(
    anchor: (f64, f64),
    hud_size: (f64, f64),
    bounds: LogicalRect,
) -> (f64, f64) {
    let margin = 8.0;
    let min_x = bounds.x + margin;
    let max_x = (bounds.right() - hud_size.0 - margin).max(min_x);
    let min_y = bounds.y + margin;
    let max_y = (bounds.bottom() - hud_size.1 - margin).max(min_y);
    (anchor.0.clamp(min_x, max_x), anchor.1.clamp(min_y, max_y))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mp4Settings {
    pub resolution: Resolution,
    pub quality: Quality,
    pub codec: Codec,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resolution {
    Native,
    #[serde(rename = "4k")]
    Uhd,
    P1440,
    #[default]
    P1080,
    P720,
}

impl Resolution {
    pub const ALL: [Self; 5] = [
        Self::Native,
        Self::Uhd,
        Self::P1440,
        Self::P1080,
        Self::P720,
    ];

    /// Fit the physical crop into a landscape or portrait box without upscaling.
    pub fn size(self, (w, h): (u32, u32)) -> (u32, u32) {
        let (long, short) = match self {
            Self::Native => (w.max(h), w.min(h)),
            Self::Uhd => (3840, 2160),
            Self::P1440 => (2560, 1440),
            Self::P1080 => (1920, 1080),
            Self::P720 => (1280, 720),
        };
        let scale = (long as f64 / w.max(h) as f64)
            .min(short as f64 / w.min(h) as f64)
            .min(1.);
        let even = |x: u32| ((x as f64 * scale).round() as u32 & !1).max(2);
        (even(w), even(h))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    #[default]
    H264,
    Hevc,
}
impl Codec {
    pub const ALL: [Self; 2] = [Self::H264, Self::Hevc];
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    #[default]
    Auto,
    High,
    Medium,
    Low,
}
impl Quality {
    pub const ALL: [Self; 4] = [Self::Auto, Self::High, Self::Medium, Self::Low];
    /// Target bits per pixel per frame. Zero delegates rate control to ScreenCaptureKit.
    pub fn bitrate(self, (w, h): (u32, u32), fps: u32) -> u32 {
        let bpp = match self {
            Self::Auto => return 0,
            Self::High => 0.16,
            Self::Medium => 0.10,
            Self::Low => 0.05,
        };
        (w as f64 * h as f64 * fps as f64 * bpp)
            .round()
            .clamp(250_000., 120_000_000.) as u32
    }
}

#[derive(Clone, Copy)]
pub enum PixelFormat {
    Bgra8,
}

/// Keep roughly 60 ms of frames, with a minimum of three surfaces.
pub fn queue_depth(fps: u32) -> u32 {
    fps.saturating_mul(60).div_ceil(1000).clamp(3, 5)
}

/// Decimal MB for the uncompressed capture queue only. Excludes row padding,
/// system allocations and the encoder's private reference frames.
pub fn buffer_mb((w, h): (u32, u32), fps: u32, format: PixelFormat) -> u64 {
    let bytes = match format {
        PixelFormat::Bgra8 => 4,
    };
    (u64::from(w) * u64::from(h) * bytes * u64::from(queue_depth(fps))).div_ceil(1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fits_physical_crop() {
        assert_eq!(Resolution::Native.size((6016, 3384)), (6016, 3384));
        assert_eq!(Resolution::P1080.size((3024, 1964)), (1662, 1080));
        assert_eq!(Resolution::P720.size((2160, 3840)), (720, 1280));
        assert_eq!(Resolution::Uhd.size((851, 481)), (850, 480));
    }
    #[test]
    fn queue_and_bitrate() {
        let size = (1920, 1080);
        assert_eq!(buffer_mb(size, 60, PixelFormat::Bgra8), 34);
        assert_eq!(buffer_mb(size, 30, PixelFormat::Bgra8), 25);
        assert_eq!(buffer_mb(size, 24, PixelFormat::Bgra8), 25);
        assert_eq!(Quality::Medium.bitrate(size, 60), 12_441_600);
        assert_eq!(Quality::Auto.bitrate(size, 60), 0);
        assert_eq!(Quality::High.bitrate((7680, 4320), 60), 120_000_000);
    }

    #[test]
    fn resolves_clipboard_file_paths() {
        let cwd = Path::new("/Users/tester/Movies");
        assert_eq!(
            resolve_clipboard_file_path(Path::new("/Users/tester/Movies/./clip.mp4"), cwd).unwrap(),
            PathBuf::from("/Users/tester/Movies/clip.mp4")
        );
        assert_eq!(
            resolve_clipboard_file_path(Path::new("./Schim/demo.gif"), cwd).unwrap(),
            PathBuf::from("/Users/tester/Movies/Schim/demo.gif")
        );
        assert!(resolve_clipboard_file_path(Path::new(""), cwd).is_err());
        assert!(resolve_clipboard_file_path(Path::new("bad\0name.mp4"), cwd).is_err());
        assert!(resolve_clipboard_file_path(Path::new("relative.mp4"), Path::new("")).is_err());
    }

    #[test]
    fn auto_copy_decision_respects_pref_latest_and_clipboard_version() {
        assert!(should_copy_recording_on_finish(
            true,
            true,
            Some(5),
            Some(5)
        ));
        assert!(should_copy_recording_on_finish(true, true, None, None));
        assert!(!should_copy_recording_on_finish(
            false,
            true,
            Some(5),
            Some(5)
        ));
        assert!(!should_copy_recording_on_finish(
            true,
            false,
            Some(5),
            Some(5)
        ));
        assert!(!should_copy_recording_on_finish(
            true,
            true,
            Some(6),
            Some(5)
        ));
        assert!(!should_copy_recording_on_finish(true, true, Some(5), None));
    }

    #[test]
    fn recording_done_hud_origin_clamps_to_monitor_bounds() {
        let bounds = LogicalRect::new(-1440.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            recording_done_hud_origin((-1500.0, -20.0), (320.0, 40.0), bounds),
            (-1432.0, 8.0)
        );
        assert_eq!(
            recording_done_hud_origin((-100.0, 950.0), (320.0, 40.0), bounds),
            (-328.0, 852.0)
        );
        assert_eq!(
            recording_done_hud_origin((-800.0, 120.0), (320.0, 40.0), bounds),
            (-800.0, 120.0)
        );
    }
}
