//! Raw RGBA image frames and QOI+LZ4 lossless CPU memory compression store.

use std::sync::Arc;

use crate::color::ColorRgba;
use crate::geometry::PhysicalRect;
use crate::CoreError;

/// Tightly packed top-left origin RGBA8 image frame.
#[derive(Debug, Clone, PartialEq)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
    pub data: Vec<u8>,
}

impl AsRef<[u8]> for RgbaFrame {
    fn as_ref(&self) -> &[u8] {
        &self.data
    }
}

impl RgbaFrame {
    pub fn new(
        width: u32,
        height: u32,
        scale_factor: f32,
        data: Vec<u8>,
    ) -> Result<Self, CoreError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or(CoreError::InvalidDimensions { width, height })?;
        if width == 0 || height == 0 {
            return Err(CoreError::InvalidDimensions { width, height });
        }
        if data.len() != expected {
            return Err(CoreError::InvalidFrameBuffer {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self {
            width,
            height,
            scale_factor: scale_factor.max(0.1),
            data,
        })
    }

    pub fn logical_size(&self) -> (f32, f32) {
        (
            self.width as f32 / self.scale_factor,
            self.height as f32 / self.scale_factor,
        )
    }

    pub fn get_pixel(&self, x: u32, y: u32) -> Option<ColorRgba> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        Some(ColorRgba::new(
            self.data[idx],
            self.data[idx + 1],
            self.data[idx + 2],
            self.data[idx + 3],
        ))
    }

    pub fn sample_clamped(&self, x: i32, y: i32) -> ColorRgba {
        let cx = x.clamp(0, (self.width as i32) - 1) as u32;
        let cy = y.clamp(0, (self.height as i32) - 1) as u32;
        self.get_pixel(cx, cy).unwrap_or(ColorRgba::BLACK)
    }

    /// Samples a `(2*radius + 1) x (2*radius + 1)` pixel grid centered at `(cx, cy)` for the loupe.
    pub fn sample_patch(&self, cx: i32, cy: i32, radius: i32) -> Vec<ColorRgba> {
        let side = (radius * 2 + 1).max(1) as usize;
        let mut out = Vec::with_capacity(side * side);
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                out.push(self.sample_clamped(cx + dx, cy + dy));
            }
        }
        out
    }

    /// Crops a physical sub-rectangle out of this frame.
    pub fn crop(&self, rect: PhysicalRect) -> Result<Self, CoreError> {
        let clamped = rect.clamp_to_bounds(self.width, self.height);
        if clamped.width == 0 || clamped.height == 0 {
            return Err(CoreError::InvalidDimensions {
                width: clamped.width,
                height: clamped.height,
            });
        }
        let row_bytes = (clamped.width as usize) * 4;
        let src_stride = (self.width as usize) * 4;
        let mut out = Vec::with_capacity(row_bytes * (clamped.height as usize));
        for row in 0..clamped.height {
            let src_y = (clamped.y as usize) + (row as usize);
            let start = src_y * src_stride + (clamped.x as usize) * 4;
            out.extend_from_slice(&self.data[start..start + row_bytes]);
        }
        Self::new(clamped.width, clamped.height, self.scale_factor, out)
    }

    /// Generates a deterministic gradient + 64px diagnostic grid frame for headless self-tests.
    pub fn synthetic_diagnostic(width: u32, height: u32, scale_factor: f32) -> Arc<Self> {
        let mut data = vec![255u8; (width as usize) * (height as usize) * 4];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
                let grid = (x % 64 < 2) || (y % 64 < 2);
                if grid {
                    data[idx] = 72;
                    data[idx + 1] = 88;
                    data[idx + 2] = 114;
                } else {
                    data[idx] = ((x * 255) / width.max(1)) as u8;
                    data[idx + 1] = ((y * 255) / height.max(1)) as u8;
                    data[idx + 2] = 128;
                }
                data[idx + 3] = 255;
            }
        }
        Arc::new(
            Self::new(width, height, scale_factor, data)
                .expect("synthetic diagnostic frame dimensions are valid"),
        )
    }
}

#[derive(Debug, Clone)]
enum StoreState {
    Active(Arc<RgbaFrame>),
    Compressed {
        qoi_lz4_bytes: Vec<u8>,
        width: u32,
        height: u32,
        scale_factor: f32,
    },
}

/// Dual-state lossless frame store supporting active uncompressed rendering
/// and low-memory QOI+LZ4 dormant compression for pinned screenshots.
#[derive(Debug, Clone)]
pub struct BaseFrameStore {
    revision: u64,
    state: StoreState,
}

impl BaseFrameStore {
    pub fn from_active(frame: Arc<RgbaFrame>) -> Self {
        Self {
            revision: 1,
            state: StoreState::Active(frame),
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn dimensions(&self) -> (u32, u32) {
        match &self.state {
            StoreState::Active(f) => (f.width, f.height),
            StoreState::Compressed { width, height, .. } => (*width, *height),
        }
    }

    pub fn scale_factor(&self) -> f32 {
        match &self.state {
            StoreState::Active(f) => f.scale_factor,
            StoreState::Compressed { scale_factor, .. } => *scale_factor,
        }
    }

    pub fn logical_size(&self) -> (f32, f32) {
        let (w, h) = self.dimensions();
        let s = self.scale_factor().max(0.1);
        (w as f32 / s, h as f32 / s)
    }

    pub fn is_compressed(&self) -> bool {
        matches!(self.state, StoreState::Compressed { .. })
    }

    pub fn active_frame(&self) -> Option<&Arc<RgbaFrame>> {
        match &self.state {
            StoreState::Active(f) => Some(f),
            StoreState::Compressed { .. } => None,
        }
    }

    /// Losslessly compresses the raw frame using QOI + LZ4 to cut RAM footprint when dormant.
    pub fn compress_to_cpu(&mut self) -> Result<usize, CoreError> {
        let frame = match &self.state {
            StoreState::Active(f) => Arc::clone(f),
            StoreState::Compressed { qoi_lz4_bytes, .. } => return Ok(qoi_lz4_bytes.len()),
        };
        let qoi_bytes = qoi::encode_to_vec(&frame.data, frame.width, frame.height)
            .map_err(|e| CoreError::Compression(e.to_string()))?;
        let compressed = lz4_flex::compress_prepend_size(&qoi_bytes);
        let len = compressed.len();
        self.state = StoreState::Compressed {
            qoi_lz4_bytes: compressed,
            width: frame.width,
            height: frame.height,
            scale_factor: frame.scale_factor,
        };
        Ok(len)
    }

    /// Restores the uncompressed `RgbaFrame` (lossless round-trip) when entering active edit/zoom.
    pub fn ensure_active(&mut self) -> Result<Arc<RgbaFrame>, CoreError> {
        match &self.state {
            StoreState::Active(f) => return Ok(Arc::clone(f)),
            StoreState::Compressed {
                qoi_lz4_bytes,
                width,
                height,
                scale_factor,
            } => {
                let qoi_bytes = lz4_flex::decompress_size_prepended(qoi_lz4_bytes)
                    .map_err(|e| CoreError::Compression(e.to_string()))?;
                let (header, rgba) = qoi::decode_to_vec(&qoi_bytes)
                    .map_err(|e| CoreError::Compression(e.to_string()))?;
                if header.width != *width || header.height != *height {
                    return Err(CoreError::Compression(format!(
                        "decoded dimensions {}x{} mismatch {}x{}",
                        header.width, header.height, width, height
                    )));
                }
                let frame = Arc::new(RgbaFrame::new(*width, *height, *scale_factor, rgba)?);
                self.state = StoreState::Active(Arc::clone(&frame));
                Ok(frame)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qoi_lz4_round_trip_is_lossless_and_saves_memory() {
        let w = 128u32;
        let h = 128u32;
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                pixels[i] = ((x * 2) % 256) as u8;
                pixels[i + 1] = ((y * 2) % 256) as u8;
                pixels[i + 2] = 42;
                pixels[i + 3] = 255;
            }
        }
        let original = Arc::new(RgbaFrame::new(w, h, 2.0, pixels.clone()).unwrap());
        let mut store = BaseFrameStore::from_active(original);
        let compressed_size = store.compress_to_cpu().unwrap();
        assert!(store.is_compressed());
        assert!(compressed_size < pixels.len());

        let restored = store.ensure_active().unwrap();
        assert!(!store.is_compressed());
        assert_eq!(restored.data, pixels);
    }

    #[test]
    fn crop_and_loupe_sampling_clamp_safely() {
        let pixels = vec![
            10, 20, 30, 255, 40, 50, 60, 255, //
            70, 80, 90, 255, 100, 110, 120, 255,
        ];
        let frame = RgbaFrame::new(2, 2, 1.0, pixels).unwrap();
        let patch = frame.sample_patch(0, 0, 1);
        assert_eq!(patch.len(), 9);
        assert_eq!(patch[0], ColorRgba::rgb(10, 20, 30));
        assert_eq!(patch[8], ColorRgba::rgb(100, 110, 120));

        let cropped = frame.crop(PhysicalRect::new(1, 0, 1, 2)).unwrap();
        assert_eq!(cropped.width, 1);
        assert_eq!(cropped.height, 2);
        assert_eq!(cropped.get_pixel(0, 0), Some(ColorRgba::rgb(40, 50, 60)));
        assert_eq!(cropped.get_pixel(0, 1), Some(ColorRgba::rgb(100, 110, 120)));
    }
}
