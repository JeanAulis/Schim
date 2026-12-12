//! Low-memory incremental vertical stitcher for scrolling ("long") screenshots.
//!
//! Instead of keeping all raw captured frames or a giant uncompressed RGBA canvas
//! in memory, [`ScrollStitcher`] keeps only:
//! - the latest reference frame (`prev_frame`) for overlap matching,
//! - a small uncompressed tail buffer (`pending_rows`, flushed every `CHUNK_HEIGHT` rows), and
//! - committed strips compressed immediately with `QOI + LZ4`.
//!
//! Consumers can stream the final image strip-by-strip via [`ScrollStitcher::for_each_rgba_chunk`]
//! directly into a streaming PNG encoder, avoiding ever materializing the full
//! uncompressed RGBA image in RAM.

use crate::{CoreError, RgbaFrame};

/// Flush pending rows into a compressed `QOI + LZ4` strip once this many rows accumulate.
const CHUNK_HEIGHT: u32 = 512;

/// Hard safety cap on total stitched physical height to bound worst-case output size.
pub const MAX_STITCH_HEIGHT: u32 = 32_768;

/// Minimum vertical scroll delta (physical pixels) accepted as a new stitched strip.
const MIN_SHIFT_PX: u32 = 8;

/// Maximum per-channel MAD (0..255) for two rows to be considered identical.
const STATIC_ROW_MAD: f32 = 2.0;

/// Maximum per-channel MAD (0..255) for an overlap match to be accepted.
const MATCH_ACCEPT_MAD: f32 = 6.5;

/// Number of horizontal luma samples per row used during the fast coarse search.
const SIG_SAMPLES: usize = 64;

/// Maximum width (pixels) of the live stitched preview thumbnail.
const PREVIEW_MAX_WIDTH: u32 = 200;

/// Maximum height (pixels) of the rolling tail kept for the live preview thumbnail
/// (`200 * 720 * 4 = 576 KB` hard cap regardless of total stitched length).
const PREVIEW_MAX_HEIGHT: u32 = 720;

/// Outcome of feeding one newly captured region frame into [`ScrollStitcher`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StitchOutcome {
    /// First frame recorded as the initial top of the long screenshot.
    Initialized,
    /// Frame matched the previous frame with `appended_rows` new physical rows added.
    Appended { appended_rows: u32 },
    /// Frame was virtually identical to the previous frame (user paused scrolling).
    Unchanged,
    /// Could not find a reliable downward scroll overlap (e.g. scrolled too fast or scrolled up).
    NoMatch,
    /// Reached [`MAX_STITCH_HEIGHT`]; no further rows can be appended.
    MaxHeightReached,
}

#[derive(Debug, Clone)]
struct CompressedStrip {
    height: u32,
    compressed: Vec<u8>,
}

/// Incremental vertical stitcher backed by `QOI + LZ4` compressed row strips.
pub struct ScrollStitcher {
    width: u32,
    scale_factor: f32,
    strips: Vec<CompressedStrip>,
    /// Uncompressed rows waiting to be flushed into `strips`.
    pending_rows: Vec<u8>,
    pending_height: u32,
    /// Keep the candidate footer in the reference frame until the next scroll confirms it.
    tail_height: u32,
    /// Most recent accepted frame (only the selected region, never full-screen).
    prev_frame: Option<RgbaFrame>,
    /// Total stitched body height (compressed strips + pending_rows), excluding the replaceable tail.
    body_height: u32,
    /// Number of accepted frames (including the initial frame).
    frame_count: u32,
    /// Downscaled rolling-tail preview buffer (`<= 576 KB`) for real-time HUD feedback.
    preview_width: u32,
    preview_rgba: Vec<u8>,
    preview_revision: u64,
}

impl ScrollStitcher {
    pub fn new(width: u32, scale_factor: f32) -> Result<Self, CoreError> {
        if width == 0 {
            return Err(CoreError::InvalidDimensions { width, height: 0 });
        }
        let preview_width = width.clamp(1, PREVIEW_MAX_WIDTH);
        Ok(Self {
            width,
            scale_factor: scale_factor.max(0.5),
            strips: Vec::new(),
            pending_rows: Vec::new(),
            pending_height: 0,
            tail_height: 0,
            prev_frame: None,
            body_height: 0,
            frame_count: 0,
            preview_width,
            preview_rgba: Vec::new(),
            preview_revision: 0,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// Current total physical pixel height of the stitched image (body + sticky footer).
    pub fn total_height(&self) -> u32 {
        self.body_height + self.tail_height
    }

    /// Number of accepted frames that contributed to the stitched image.
    pub fn frame_count(&self) -> u32 {
        self.frame_count
    }

    /// Approximate heap bytes currently held by compressed strips + pending buffers.
    pub fn memory_bytes(&self) -> usize {
        let compressed: usize = self.strips.iter().map(|s| s.compressed.len()).sum();
        let prev = self.prev_frame.as_ref().map_or(0, |f| f.data.len());
        compressed + self.pending_rows.len() + prev + self.preview_rgba.len()
    }

    /// Monotonically increasing revision bumped whenever the rolling preview thumbnail changes.
    pub fn preview_revision(&self) -> u64 {
        self.preview_revision
    }

    /// Returns a compact (`<= 576 KB`) rolling-tail RGBA snapshot of the stitched result for live UI preview.
    pub fn preview_snapshot(&self) -> Option<RgbaFrame> {
        let mut rgba = self.preview_rgba.clone();
        if let Some(tail) = self.tail_rows() {
            self.sample_rows(&mut rgba, tail, self.tail_height);
        }
        let height = rgba.len() as u32 / (self.preview_width * 4);
        RgbaFrame::new(self.preview_width, height, 1.0, rgba).ok()
    }

    fn tail_rows(&self) -> Option<&[u8]> {
        if self.tail_height == 0 {
            return None;
        }
        let frame = self.prev_frame.as_ref()?;
        let bytes = self.tail_height as usize * self.width as usize * 4;
        Some(&frame.data[frame.data.len() - bytes..])
    }

    /// Feeds the next captured region frame into the stitcher.
    pub fn push_frame(&mut self, frame: RgbaFrame) -> Result<StitchOutcome, CoreError> {
        if frame.width != self.width || frame.height == 0 {
            return Err(CoreError::InvalidDimensions {
                width: frame.width,
                height: frame.height,
            });
        }

        let Some(prev) = self.prev_frame.as_ref() else {
            let body = frame.height - frame.height / 4;
            let end = body as usize * self.width as usize * 4;
            self.append_body_rows(&frame.data[..end], body)?;
            self.tail_height = frame.height - body;
            self.prev_frame = Some(frame);
            self.frame_count = 1;
            return Ok(StitchOutcome::Initialized);
        };

        if prev.height != frame.height {
            return Err(CoreError::InvalidDimensions {
                width: frame.width,
                height: frame.height,
            });
        }

        if self.total_height() >= MAX_STITCH_HEIGHT {
            return Ok(StitchOutcome::MaxHeightReached);
        }

        let h = frame.height;
        let stride = (self.width as usize) * 4;
        let (x_start, x_end) = active_x_range(self.width);

        // 1. Detect sticky top header and sticky bottom footer between prev and curr.
        let max_sticky_top = h / 3;
        let mut sticky_top = 0u32;
        while sticky_top < max_sticky_top {
            let mad = row_mad(
                &prev.data,
                &frame.data,
                sticky_top,
                sticky_top,
                stride,
                x_start,
                x_end,
            );
            if mad <= STATIC_ROW_MAD {
                sticky_top += 1;
            } else {
                break;
            }
        }

        let max_sticky_bottom = h / 4;
        let mut sticky_bottom = 0u32;
        while sticky_bottom < max_sticky_bottom && sticky_top + sticky_bottom < h {
            let y = h - 1 - sticky_bottom;
            let mad = row_mad(&prev.data, &frame.data, y, y, stride, x_start, x_end);
            if mad <= STATIC_ROW_MAD {
                sticky_bottom += 1;
            } else {
                break;
            }
        }

        let scroll_top = sticky_top;
        let scroll_bottom = h.saturating_sub(sticky_bottom);
        let scroll_h = scroll_bottom.saturating_sub(scroll_top);
        if scroll_h < 48 {
            return Ok(StitchOutcome::Unchanged);
        }

        // 2. Check if the scrollable interior actually changed (zero-shift MAD).
        let zero_mad = overlap_mad(
            &prev.data,
            &frame.data,
            scroll_top,
            scroll_top,
            scroll_h,
            stride,
            x_start,
            x_end,
            24,
        );
        if zero_mad <= 1.5 {
            return Ok(StitchOutcome::Unchanged);
        }

        // 3. Coarse-to-fine search for downward scroll shift `dy`.
        let Some(dy) = find_vertical_shift(
            &prev.data,
            &frame.data,
            scroll_top,
            scroll_h,
            stride,
            x_start,
            x_end,
            zero_mad,
        ) else {
            return Ok(StitchOutcome::NoMatch);
        };

        // The bottom quarter can contain a sticky footer. Commit only the rows that
        // scroll out of that quarter, then replace it with the latest viewport tail.
        let append_h = dy.min(MAX_STITCH_HEIGHT - self.total_height());
        let tail_start = h - self.tail_height;
        // A truncated final frame cannot supply the whole tail. Commit its earliest
        // revealed rows now and retain just the fixed footer at the height limit.
        let next_tail = if append_h < dy {
            sticky_bottom
        } else {
            self.tail_height
        };
        let commit = append_h + self.tail_height - next_tail;
        let from_previous = commit.min(scroll_bottom - tail_start);
        let remaining = commit - from_previous;
        let previous = self.prev_frame.take().expect("matched reference frame");
        let start = tail_start as usize * stride;
        let end = start + from_previous as usize * stride;
        let result = self.append_body_rows(&previous.data[start..end], from_previous);
        self.prev_frame = Some(previous);
        result?;
        if remaining > 0 {
            let first_new = (scroll_bottom - dy) as usize * stride;
            let end = first_new + remaining as usize * stride;
            self.append_body_rows(&frame.data[first_new..end], remaining)?;
        }

        self.tail_height = next_tail;
        self.prev_frame = Some(frame);
        self.frame_count += 1;
        Ok(StitchOutcome::Appended {
            appended_rows: append_h,
        })
    }

    /// Streams the stitched image strip-by-strip as raw RGBA8 rows without
    /// allocating the full uncompressed image in RAM.
    pub fn for_each_rgba_chunk<E, F>(&self, mut f: F) -> Result<(), E>
    where
        F: FnMut(u32, &[u8]) -> Result<(), E>,
        E: From<CoreError>,
    {
        for strip in &self.strips {
            let qoi_bytes = lz4_flex::decompress_size_prepended(&strip.compressed)
                .map_err(|e| CoreError::Compression(e.to_string()))?;
            let (header, rgba) = qoi::decode_to_vec(&qoi_bytes)
                .map_err(|e| CoreError::Compression(e.to_string()))?;
            if header.width != self.width || header.height != strip.height {
                return Err(CoreError::InvalidDimensions {
                    width: header.width,
                    height: header.height,
                }
                .into());
            }
            f(strip.height, &rgba)?;
        }
        if self.pending_height > 0 {
            f(self.pending_height, &self.pending_rows)?;
        }
        if let Some(tail) = self.tail_rows() {
            f(self.tail_height, tail)?;
        }
        Ok(())
    }

    /// Materializes the entire stitched image as a single [`RgbaFrame`].
    /// Prefer [`Self::for_each_rgba_chunk`] for saving/copying PNGs with minimal peak RAM.
    pub fn assemble_rgba_frame(&self) -> Result<RgbaFrame, CoreError> {
        let total_h = self.total_height();
        if total_h == 0 {
            return Err(CoreError::InvalidDimensions {
                width: self.width,
                height: 0,
            });
        }
        let stride = (self.width as usize) * 4;
        let mut data = Vec::with_capacity(stride * (total_h as usize));
        self.for_each_rgba_chunk::<CoreError, _>(|_h, chunk| {
            data.extend_from_slice(chunk);
            Ok(())
        })?;
        RgbaFrame::new(self.width, total_h, self.scale_factor, data)
    }

    fn append_body_rows(&mut self, rows: &[u8], row_count: u32) -> Result<(), CoreError> {
        if row_count == 0 {
            return Ok(());
        }
        let stride = (self.width as usize) * 4;
        debug_assert_eq!(rows.len(), stride * (row_count as usize));

        let mut preview = std::mem::take(&mut self.preview_rgba);
        self.sample_rows(&mut preview, rows, row_count);
        self.preview_rgba = preview;
        self.preview_revision += 1;

        let chunk_bytes = (CHUNK_HEIGHT as usize) * stride;
        let mut remaining_rows = row_count;
        let mut offset = 0usize;

        if self.pending_height > 0 && self.pending_height + remaining_rows >= CHUNK_HEIGHT {
            let need_rows = CHUNK_HEIGHT - self.pending_height;
            let need_bytes = (need_rows as usize) * stride;
            self.pending_rows
                .extend_from_slice(&rows[offset..offset + need_bytes]);
            debug_assert_eq!(self.pending_rows.len(), chunk_bytes);
            self.strips
                .push(encode_full_strip(self.width, &self.pending_rows)?);
            self.pending_rows.clear();
            self.pending_height = 0;
            offset += need_bytes;
            remaining_rows -= need_rows;
        }

        while remaining_rows >= CHUNK_HEIGHT {
            self.strips.push(encode_full_strip(
                self.width,
                &rows[offset..offset + chunk_bytes],
            )?);
            offset += chunk_bytes;
            remaining_rows -= CHUNK_HEIGHT;
        }

        if remaining_rows > 0 {
            self.pending_rows.extend_from_slice(&rows[offset..]);
            self.pending_height += remaining_rows;
        }

        self.body_height += row_count;
        Ok(())
    }

    /// Sample on one integer grid across strips and the replaceable tail.
    fn sample_rows(&self, rgba: &mut Vec<u8>, rows: &[u8], count: u32) {
        let width = u64::from(self.width);
        let preview_width = u64::from(self.preview_width);
        let first = u64::from(self.body_height) * preview_width / width;
        let end = u64::from(self.body_height + count) * preview_width / width;
        let limit = u64::from(PREVIEW_MAX_HEIGHT);
        let stride = self.preview_width as usize * 4;
        let keep = (limit.saturating_sub(end - first) as usize) * stride;
        if rgba.len() > keep {
            rgba.drain(..rgba.len() - keep);
        }
        for y in first.max(end.saturating_sub(limit))..end {
            let source_y = ((y + 1) * width - 1) / preview_width - u64::from(self.body_height);
            let start = (source_y * width) as usize * 4;
            for x in 0..preview_width {
                let pixel = start + (x * width / preview_width) as usize * 4;
                rgba.extend_from_slice(&rows[pixel..pixel + 4]);
            }
        }
    }
}

fn encode_full_strip(width: u32, rgba: &[u8]) -> Result<CompressedStrip, CoreError> {
    let qoi_encoded = qoi::encode_to_vec(rgba, width, CHUNK_HEIGHT)
        .map_err(|e| CoreError::Compression(e.to_string()))?;
    let compressed = lz4_flex::compress_prepend_size(&qoi_encoded);
    Ok(CompressedStrip {
        height: CHUNK_HEIGHT,
        compressed,
    })
}

/// Excludes a small margin on the left/right edges so macOS overlay scrollbars and
/// window borders do not interfere with row matching.
fn active_x_range(width: u32) -> (u32, u32) {
    if width <= 48 {
        return (0, width);
    }
    let left_margin = (width / 32).min(12);
    let right_margin = (width / 16).clamp(20, 48).min(width / 4);
    (left_margin, width.saturating_sub(right_margin))
}

fn row_mad(a: &[u8], b: &[u8], ya: u32, yb: u32, stride: usize, x_start: u32, x_end: u32) -> f32 {
    let span = x_end.saturating_sub(x_start);
    if span == 0 {
        return 0.0;
    }
    let step = (span / 96).max(1);
    let row_a = (ya as usize) * stride;
    let row_b = (yb as usize) * stride;
    let mut sum = 0u64;
    let mut count = 0u64;
    let mut x = x_start;
    while x < x_end {
        let off_a = row_a + (x as usize) * 4;
        let off_b = row_b + (x as usize) * 4;
        sum += u64::from(a[off_a].abs_diff(b[off_b]));
        sum += u64::from(a[off_a + 1].abs_diff(b[off_b + 1]));
        sum += u64::from(a[off_a + 2].abs_diff(b[off_b + 2]));
        count += 3;
        x += step;
    }
    if count == 0 {
        0.0
    } else {
        sum as f32 / count as f32
    }
}

#[allow(clippy::too_many_arguments)]
fn overlap_mad(
    prev: &[u8],
    curr: &[u8],
    prev_start_y: u32,
    curr_start_y: u32,
    overlap_h: u32,
    stride: usize,
    x_start: u32,
    x_end: u32,
    max_rows: u32,
) -> f32 {
    if overlap_h == 0 {
        return 255.0;
    }
    let samples = max_rows.clamp(1, overlap_h);
    let mut total = 0.0f32;
    for i in 0..samples {
        let rel = if samples == 1 {
            0
        } else {
            ((u64::from(i) * u64::from(overlap_h - 1)) / u64::from(samples - 1)) as u32
        };
        total += row_mad(
            prev,
            curr,
            prev_start_y + rel,
            curr_start_y + rel,
            stride,
            x_start,
            x_end,
        );
    }
    total / samples as f32
}

/// Computes compact horizontal luma signatures (`scroll_h * SIG_SAMPLES` bytes)
/// for fast coarse vertical shift estimation.
fn build_row_signatures(
    rgba: &[u8],
    scroll_top: u32,
    scroll_h: u32,
    stride: usize,
    x_start: u32,
    x_end: u32,
) -> Vec<u8> {
    let span = x_end.saturating_sub(x_start).max(1);
    let mut sig = vec![0u8; (scroll_h as usize) * SIG_SAMPLES];
    let mut xs = [0usize; SIG_SAMPLES];
    for (i, slot) in xs.iter_mut().enumerate() {
        let x = x_start + ((i as u32) * span) / (SIG_SAMPLES as u32);
        *slot = (x.min(x_end.saturating_sub(1)) as usize) * 4;
    }
    for r in 0..scroll_h {
        let row_off = ((scroll_top + r) as usize) * stride;
        let dst_off = (r as usize) * SIG_SAMPLES;
        for (i, &x_off) in xs.iter().enumerate() {
            let p = row_off + x_off;
            // Fast integer Rec.601 luma approximation.
            let luma = (u32::from(rgba[p]) * 77
                + u32::from(rgba[p + 1]) * 150
                + u32::from(rgba[p + 2]) * 29)
                >> 8;
            sig[dst_off + i] = luma as u8;
        }
    }
    sig
}

#[allow(clippy::too_many_arguments)]
fn find_vertical_shift(
    prev: &[u8],
    curr: &[u8],
    scroll_top: u32,
    scroll_h: u32,
    stride: usize,
    x_start: u32,
    x_end: u32,
    zero_mad: f32,
) -> Option<u32> {
    let min_overlap = (scroll_h / 6).max(32);
    if scroll_h <= min_overlap + MIN_SHIFT_PX {
        return None;
    }
    let max_shift = scroll_h - min_overlap;

    let sig_prev = build_row_signatures(prev, scroll_top, scroll_h, stride, x_start, x_end);
    let sig_curr = build_row_signatures(curr, scroll_top, scroll_h, stride, x_start, x_end);

    // Fast luma-signature pass at 1-px vertical resolution so crisp 1–2 px text strokes
    // never fall between coarse steps. Keeps the top 5 candidates for full RGB verification.
    let mut top_candidates: [(u32, f32); 5] = [(0, f32::MAX); 5];
    for dy in MIN_SHIFT_PX..=max_shift {
        let overlap_h = scroll_h - dy;
        let samples = 16u32.min(overlap_h);
        let mut sum = 0u64;
        for i in 0..samples {
            let rel = if samples == 1 {
                0
            } else {
                ((u64::from(i) * u64::from(overlap_h - 1)) / u64::from(samples - 1)) as usize
            };
            let a_off = (rel + dy as usize) * SIG_SAMPLES;
            let b_off = rel * SIG_SAMPLES;
            let a_slice = &sig_prev[a_off..a_off + SIG_SAMPLES];
            let b_slice = &sig_curr[b_off..b_off + SIG_SAMPLES];
            for k in 0..SIG_SAMPLES {
                sum += u64::from(a_slice[k].abs_diff(b_slice[k]));
            }
        }
        let mad = sum as f32 / (f64::from(samples) * SIG_SAMPLES as f64) as f32;
        if mad < top_candidates[4].1 {
            top_candidates[4] = (dy, mad);
            top_candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
        }
    }

    // Fine RGB verification around each top candidate.
    let mut best_dy = 0u32;
    let mut best_mad = f32::MAX;
    for &(cand_dy, cand_luma_mad) in &top_candidates {
        if cand_dy == 0 || cand_luma_mad > 18.0 {
            continue;
        }
        let overlap_h = scroll_h - cand_dy;
        let mad = overlap_mad(
            prev,
            curr,
            scroll_top + cand_dy,
            scroll_top,
            overlap_h,
            stride,
            x_start,
            x_end,
            40,
        );
        if mad < best_mad {
            best_mad = mad;
            best_dy = cand_dy;
        }
    }

    if best_dy >= MIN_SHIFT_PX && best_mad <= MATCH_ACCEPT_MAD && best_mad < zero_mad * 0.45 {
        Some(best_dy)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generates a synthetic tall document with distinct horizontal color/pattern bands
    /// so every scroll offset has a unique visual signature.
    fn make_synthetic_page(width: u32, height: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
        for y in 0..height {
            let band = y / 18;
            let r = ((band.wrapping_mul(73) + y.wrapping_mul(3)) % 256) as u8;
            let g = ((band.wrapping_mul(137) + (y % 29).wrapping_mul(7)) % 256) as u8;
            let b = ((band.wrapping_mul(199) + (y / 7).wrapping_mul(11)) % 256) as u8;
            for x in 0..width {
                let off = ((y * width + x) as usize) * 4;
                let stripe = ((x.wrapping_mul(5) + y.wrapping_mul(13)) % 32) as u8;
                buf[off] = r.wrapping_add(stripe);
                buf[off + 1] = g.wrapping_add(stripe / 2);
                buf[off + 2] = b;
                buf[off + 3] = 255;
            }
        }
        buf
    }

    fn slice_viewport(
        page: &[u8],
        width: u32,
        y_offset: u32,
        view_h: u32,
        sticky_top: u32,
        sticky_bottom: u32,
    ) -> RgbaFrame {
        let stride = (width as usize) * 4;
        let mut data = vec![0u8; stride * (view_h as usize)];
        for y in 0..view_h {
            let src_y = if y < sticky_top {
                y
            } else if y >= view_h - sticky_bottom {
                // Fixed bottom bar pattern.
                let dst_off = (y as usize) * stride;
                for x in 0..width {
                    let p = dst_off + (x as usize) * 4;
                    data[p] = 30;
                    data[p + 1] = 32;
                    data[p + 2] = 38;
                    data[p + 3] = 255;
                }
                continue;
            } else {
                y_offset + y
            };
            let src_off = (src_y as usize) * stride;
            let dst_off = (y as usize) * stride;
            data[dst_off..dst_off + stride].copy_from_slice(&page[src_off..src_off + stride]);
        }
        RgbaFrame::new(width, view_h, 2.0, data).unwrap()
    }

    #[test]
    fn stitches_scrolling_frames_losslessly_with_chunk_compression() {
        let w = 240;
        let view_h = 300;
        let page = make_synthetic_page(w, 1600);
        let mut stitcher = ScrollStitcher::new(w, 2.0).unwrap();

        let offsets = [0u32, 0, 90, 210, 355, 500, 680, 860, 1020];
        let expected_outcomes = [
            StitchOutcome::Initialized,
            StitchOutcome::Unchanged,
            StitchOutcome::Appended { appended_rows: 90 },
            StitchOutcome::Appended { appended_rows: 120 },
            StitchOutcome::Appended { appended_rows: 145 },
            StitchOutcome::Appended { appended_rows: 145 },
            StitchOutcome::Appended { appended_rows: 180 },
            StitchOutcome::Appended { appended_rows: 180 },
            StitchOutcome::Appended { appended_rows: 160 },
        ];

        for (&off, &expected) in offsets.iter().zip(expected_outcomes.iter()) {
            let frame = slice_viewport(&page, w, off, view_h, 0, 0);
            let outcome = stitcher.push_frame(frame).unwrap();
            assert_eq!(outcome, expected, "mismatch at offset {off}");
        }

        let expected_h = 1020 + view_h;
        assert_eq!(stitcher.total_height(), expected_h);
        assert!(
            stitcher.strips.len() >= 2,
            "expected QOI+LZ4 chunks to flush"
        );

        let preview = stitcher
            .preview_snapshot()
            .expect("live preview should be populated");
        assert!(preview.width <= PREVIEW_MAX_WIDTH);
        assert!(preview.height <= PREVIEW_MAX_HEIGHT);
        assert!(preview.data.len() <= (PREVIEW_MAX_WIDTH * PREVIEW_MAX_HEIGHT * 4) as usize);

        let assembled = stitcher.assemble_rgba_frame().unwrap();
        assert_eq!(assembled.width, w);
        assert_eq!(assembled.height, expected_h);
        let expected_bytes = (w as usize) * (expected_h as usize) * 4;
        assert_eq!(&assembled.data[..], &page[..expected_bytes]);
    }

    #[test]
    fn handles_sticky_header_and_footer_without_duplicating_them() {
        let w = 240;
        let view_h = 300;
        let sticky_top = 40;
        let sticky_bottom = 32;
        let page = make_synthetic_page(w, 1000);
        let mut stitcher = ScrollStitcher::new(w, 2.0).unwrap();

        let f0 = slice_viewport(&page, w, 0, view_h, sticky_top, sticky_bottom);
        let f1 = slice_viewport(&page, w, 80, view_h, sticky_top, sticky_bottom);
        let f2 = slice_viewport(&page, w, 175, view_h, sticky_top, sticky_bottom);

        assert_eq!(stitcher.push_frame(f0).unwrap(), StitchOutcome::Initialized);
        assert_eq!(
            stitcher.push_frame(f1).unwrap(),
            StitchOutcome::Appended { appended_rows: 80 }
        );
        assert_eq!(
            stitcher.push_frame(f2).unwrap(),
            StitchOutcome::Appended { appended_rows: 95 }
        );
        // Total height = initial view_h + 80 + 95 (sticky header & footer appear only once).
        assert_eq!(stitcher.total_height(), view_h + 175);
    }

    #[test]
    fn preview_and_export_keep_one_footer_across_strip_and_preview_boundaries() {
        for (w, h) in [(160, 512), (350, 1040)] {
            let page = make_synthetic_page(w, h + 1100);
            let mut stitcher = ScrollStitcher::new(w, 2.0).unwrap();
            for offset in [0, 35, 200, 395, 575, 720, 900] {
                let frame = slice_viewport(&page, w, offset, h, 32, 48);
                stitcher.push_frame(frame).unwrap();
                let expected = slice_viewport(&page, w, 0, h + offset, 32, 48);
                let mut reference = ScrollStitcher::new(w, 2.0).unwrap();
                reference
                    .append_body_rows(&expected.data, expected.height)
                    .unwrap();
                let preview = stitcher.preview_snapshot().unwrap();
                let target = reference.preview_snapshot().unwrap();
                assert_eq!(preview.height, target.height, "offset {offset}");
                assert!(
                    preview.data == target.data,
                    "preview seam at {offset}, viewport {h}"
                );
                assert!(
                    stitcher.assemble_rgba_frame().unwrap().data == expected.data,
                    "export seam at {offset}, viewport {h}"
                );
            }
        }
    }

    #[test]
    fn capped_scroll_keeps_the_first_revealed_rows_and_footer() {
        let width = 64;
        let height = 512;
        let offset = MAX_STITCH_HEIGHT - height - 15;
        let page = make_synthetic_page(width, MAX_STITCH_HEIGHT + 300);
        let mut stitcher = ScrollStitcher::new(width, 1.0).unwrap();
        stitcher
            .append_body_rows(&page[..(offset * width * 4) as usize], offset)
            .unwrap();
        for y in [offset, offset + 200] {
            stitcher
                .push_frame(slice_viewport(&page, width, y, height, 0, 32))
                .unwrap();
        }
        let target = slice_viewport(&page, width, 0, MAX_STITCH_HEIGHT, 0, 32);
        assert_eq!(stitcher.total_height(), MAX_STITCH_HEIGHT);
        assert!(stitcher.assemble_rgba_frame().unwrap().data == target.data);
    }

    #[test]
    fn rejects_unrelated_frame_as_no_match() {
        let w = 200;
        let view_h = 240;
        let page = make_synthetic_page(w, 1200);
        let mut stitcher = ScrollStitcher::new(w, 1.0).unwrap();

        let f0 = slice_viewport(&page, w, 0, view_h, 0, 0);
        let f_jump = slice_viewport(&page, w, 700, view_h, 0, 0);
        assert_eq!(stitcher.push_frame(f0).unwrap(), StitchOutcome::Initialized);
        assert_eq!(stitcher.push_frame(f_jump).unwrap(), StitchOutcome::NoMatch);
        assert_eq!(stitcher.total_height(), view_h);
    }

    #[test]
    fn append_body_rows_handles_multi_chunk_batches_and_exact_boundaries() {
        let w = 64;
        let stride = (w as usize) * 4;
        let total_h = 100 + 1200 + 748 + 40;
        let page = make_synthetic_page(w, total_h);
        let mut stitcher = ScrollStitcher::new(w, 1.0).unwrap();

        let mut y = 0usize;
        let mut push = |stitcher: &mut ScrollStitcher, rows: u32| {
            let bytes = (rows as usize) * stride;
            stitcher
                .append_body_rows(&page[y..y + bytes], rows)
                .unwrap();
            y += bytes;
        };

        // 1. Partial tail (< CHUNK_HEIGHT)
        push(&mut stitcher, 100);
        assert_eq!(stitcher.strips.len(), 0);
        assert_eq!(stitcher.pending_height, 100);

        // 2. Spans existing tail (412) + 1 full chunk (512) + remainder (276)
        push(&mut stitcher, 1200);
        assert_eq!(stitcher.strips.len(), 2);
        assert_eq!(stitcher.pending_height, 276);
        assert_eq!(stitcher.pending_rows.len(), 276 * stride);

        // 3. Exact boundary: fills tail (236) + 1 full chunk (512), leaving 0 pending
        push(&mut stitcher, 748);
        assert_eq!(stitcher.strips.len(), 4);
        assert_eq!(stitcher.pending_height, 0);
        assert!(stitcher.pending_rows.is_empty());

        // 4. Small trailing remainder
        push(&mut stitcher, 40);
        assert_eq!(stitcher.strips.len(), 4);
        assert_eq!(stitcher.pending_height, 40);
        assert_eq!(stitcher.total_height(), total_h);

        let assembled = stitcher.assemble_rgba_frame().unwrap();
        assert_eq!(assembled.height, total_h);
        assert_eq!(&assembled.data[..], &page[..]);
        assert!(stitcher.preview_snapshot().is_some());
    }
}
