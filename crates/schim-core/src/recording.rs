//! MP4 settings shared by capture and the settings preview.
use serde::{Deserialize, Serialize};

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
}
