//! Palette-quantized GIF encoder for Schim screen recordings.

use std::io::Write;
use thiserror::Error;

/// Errors returned during GIF encoding.
#[derive(Debug, Error)]
pub enum GifEncodeError {
    #[error("invalid dimensions: {width}x{height}")]
    InvalidDimensions { width: u16, height: u16 },
    #[error("pixel buffer length mismatch: expected {expected}, got {actual}")]
    BufferLengthMismatch { expected: usize, actual: usize },
    #[error("gif encoding failed: {0}")]
    Encoding(#[from] gif::EncodingError),
    #[error("io failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Configuration for a streaming GIF encoding session.
#[derive(Debug, Clone, Copy)]
pub struct GifConfig {
    pub width: u16,
    pub height: u16,
    /// Delay per frame in units of 10ms (e.g. `10` = 100ms / 10fps).
    pub default_delay_cs: u16,
    /// Quantization quality in range `1..=30` (1 = highest quality, 10 = balanced).
    pub quant_sample_factor: i32,
    /// Repeat count: `0` means infinite loop.
    pub repeat_count: u16,
}

impl Default for GifConfig {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            default_delay_cs: 7,
            quant_sample_factor: 10,
            repeat_count: 0,
        }
    }
}

/// Streaming palette-quantized GIF encoder backed by `gif` and `color_quant`.
pub struct GifEncoder<W: Write> {
    encoder: gif::Encoder<W>,
    width: u16,
    height: u16,
    default_delay_cs: u16,
    quant_sample_factor: i32,
}

impl<W: Write> GifEncoder<W> {
    /// Creates a new GIF stream writer with infinite looping by default.
    pub fn new(writer: W, config: GifConfig) -> Result<Self, GifEncodeError> {
        if config.width == 0 || config.height == 0 {
            return Err(GifEncodeError::InvalidDimensions {
                width: config.width,
                height: config.height,
            });
        }
        let mut encoder = gif::Encoder::new(writer, config.width, config.height, &[])?;
        let repeat = if config.repeat_count == 0 {
            gif::Repeat::Infinite
        } else {
            gif::Repeat::Finite(config.repeat_count)
        };
        encoder.set_repeat(repeat)?;

        Ok(Self {
            encoder,
            width: config.width,
            height: config.height,
            default_delay_cs: config.default_delay_cs.max(2),
            quant_sample_factor: config.quant_sample_factor.clamp(1, 30),
        })
    }

    /// Encodes a single RGBA8 frame (top-left origin, tightly packed) into the GIF stream.
    pub fn write_rgba_frame(
        &mut self,
        rgba: &[u8],
        delay_cs: Option<u16>,
    ) -> Result<(), GifEncodeError> {
        let expected = (self.width as usize) * (self.height as usize) * 4;
        if rgba.len() != expected {
            return Err(GifEncodeError::BufferLengthMismatch {
                expected,
                actual: rgba.len(),
            });
        }

        let nq = color_quant::NeuQuant::new(self.quant_sample_factor, 256, rgba);
        let palette = nq.color_map_rgb();
        let mut indices = Vec::with_capacity((self.width as usize) * (self.height as usize));
        for px in rgba.chunks_exact(4) {
            indices.push(nq.index_of(px) as u8);
        }

        let mut frame = gif::Frame::from_palette_pixels(
            self.width,
            self.height,
            indices,
            palette,
            None,
        );
        frame.delay = delay_cs.unwrap_or(self.default_delay_cs).max(2);
        self.encoder.write_frame(&frame)?;
        Ok(())
    }

    /// Flushes and finishes the GIF stream, returning the inner writer.
    pub fn finish(self) -> Result<W, GifEncodeError> {
        Ok(self.encoder.into_inner()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_two_frame_gif() {
        let mut buf = Vec::new();
        let cfg = GifConfig {
            width: 4,
            height: 4,
            default_delay_cs: 5,
            quant_sample_factor: 1,
            repeat_count: 0,
        };
        let mut enc = GifEncoder::new(&mut buf, cfg).unwrap();
        let red_frame = [255, 0, 0, 255].repeat(16);
        let blue_frame = [0, 0, 255, 255].repeat(16);
        enc.write_rgba_frame(&red_frame, None).unwrap();
        enc.write_rgba_frame(&blue_frame, Some(10)).unwrap();
        drop(enc);

        assert!(buf.starts_with(b"GIF89a"));
        assert_eq!(buf.last().copied(), Some(0x3B));
    }
}
