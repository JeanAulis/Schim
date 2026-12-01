//! RGBA colors and color-picker output formats (HEX / RGB / HSL / OKLCH).

use serde::{Deserialize, Serialize};

/// 8-bit sRGB + Alpha color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorRgba {
    pub const RED: Self = Self::rgb(239, 68, 68);
    pub const ORANGE: Self = Self::rgb(249, 115, 22);
    pub const YELLOW: Self = Self::rgb(250, 204, 21);
    pub const GREEN: Self = Self::rgb(34, 197, 94);
    pub const BLUE: Self = Self::rgb(59, 130, 246);
    pub const PURPLE: Self = Self::rgb(168, 85, 247);
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const BLACK: Self = Self::rgb(24, 24, 27);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    pub fn to_f32_array(self) -> [f32; 4] {
        [
            f32::from(self.r) / 255.0,
            f32::from(self.g) / 255.0,
            f32::from(self.b) / 255.0,
            f32::from(self.a) / 255.0,
        ]
    }
}

/// Supported color-picker clipboard formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ColorFormat {
    #[default]
    Hex,
    Rgb,
    Hsl,
    Oklch,
}

impl ColorFormat {
    pub const fn next(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hsl,
            Self::Hsl => Self::Oklch,
            Self::Oklch => Self::Hex,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX",
            Self::Rgb => "RGB",
            Self::Hsl => "HSL",
            Self::Oklch => "OKLCH",
        }
    }

    pub fn format(self, color: ColorRgba) -> String {
        match self {
            Self::Hex => format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b),
            Self::Rgb => format!("rgb({}, {}, {})", color.r, color.g, color.b),
            Self::Hsl => {
                let (h, s, l) = rgb_to_hsl(color.r, color.g, color.b);
                format!("hsl({:.0}, {:.0}%, {:.0}%)", h, s * 100.0, l * 100.0)
            }
            Self::Oklch => {
                let (l, c, h) = rgb_to_oklch(color.r, color.g, color.b);
                format!("oklch({:.1}% {:.3} {:.1})", l * 100.0, c, h)
            }
        }
    }
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let rf = f64::from(r) / 255.0;
    let gf = f64::from(g) / 255.0;
    let bf = f64::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;

    if d < 1e-7 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - rf).abs() < 1e-7 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-7 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h *= 60.0;
    (h, s, l)
}

fn srgb_to_linear(c: u8) -> f64 {
    let v = f64::from(c) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_to_oklch(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let lr = srgb_to_linear(r);
    let lg = srgb_to_linear(g);
    let lb = srgb_to_linear(b);

    let l = (0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb).cbrt();
    let m = (0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb).cbrt();
    let s = (0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb).cbrt();

    let ok_l = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
    let ok_a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let ok_b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;

    let c = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let h = if c < 1e-6 {
        0.0
    } else {
        let mut deg = ok_b.atan2(ok_a).to_degrees();
        if deg < 0.0 {
            deg += 360.0;
        }
        deg
    };
    (ok_l, c, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_formats_cycle_and_format_accurately() {
        let c = ColorRgba::rgb(255, 87, 51);
        assert_eq!(ColorFormat::Hex.format(c), "#FF5733");
        assert_eq!(ColorFormat::Rgb.format(c), "rgb(255, 87, 51)");
        assert!(ColorFormat::Hsl.format(c).starts_with("hsl(11, 100%, 60%)"));
        assert!(ColorFormat::Oklch.format(c).starts_with("oklch("));
        assert_eq!(
            ColorFormat::Hex.next().next().next().next(),
            ColorFormat::Hex
        );
    }
}
