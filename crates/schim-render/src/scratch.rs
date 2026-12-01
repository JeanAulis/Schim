//! Sizing of vello's bump-allocated scratch buffers.
//!
//! Upstream vello 0.12 hands every render the same fixed scratch buffers (lines, tiles,
//! segment counts, segments, per-tile command lists, ...: about 165 MiB of GPU memory, whatever
//! the scene) and keeps them pooled for as long as the renderer lives, so they stay resident
//! while any window is open. Our patched vello (`third_party/README.md`) takes the capacities
//! per render and reports what the render used. [`ScratchBudget`] picks them: start small,
//! grow when a render overflows (the caller redoes that render, so an overflowing frame never
//! reaches the screen), grow ahead when usage nears capacity, and shrink back once recent
//! renders need far less.

use vello::low_level::vello_encoding::{LineSoup, PathSegment, SegmentCount, Tile};
use vello::{BumpAllocators, BumpBufferSizes};

/// Capacities a renderer starts with and never shrinks below (about 4 MiB): room for what
/// `examples/mem_bench` measured on a 2560x1600@2x display, with headroom. The capture
/// overlay with annotations peaked at 3.3K lines, 19K tiles and 5.1K segments; the settings
/// window at 22K lines, 25K tiles and 28K segments; neither needed ptcl beyond each tile's
/// fixed block, nor any blend spill. So switching between our windows does not resize.
const BASE: BumpBufferSizes = BumpBufferSizes {
    lines: 1 << 16,
    binning: 1 << 12,
    tiles: 1 << 16,
    seg_counts: 1 << 16,
    ptcl: 1 << 14,
    blend: 1 << 12,
};

/// Renders between decisions to shrink.
const SHRINK_WINDOW: u32 = 32;

/// Bits of `BumpAllocators::failed` (`shader/shared/bump.wgsl`).
const STAGE_BINNING: u32 = 0x1;
const STAGE_TILE_ALLOC: u32 = 0x2;
const STAGE_FLATTEN: u32 = 0x4;
const STAGE_PATH_COUNT: u32 = 0x8;

/// Bytes per element of each bump-allocated buffer.
const LINE_BYTES: u64 = size_of::<LineSoup>() as u64;
const TILE_BYTES: u64 = size_of::<Tile>() as u64;
/// A segment count plus the segment the segment buffer holds for it.
const SEG_BYTES: u64 = (size_of::<SegmentCount>() + size_of::<PathSegment>()) as u64;
const WORD_BYTES: u64 = 4;

/// What [`ScratchBudget::record`] concluded about a render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The render fit. `resized` when the capacities changed for the next render.
    Fit { resized: bool },
    /// The render overflowed and drew nothing; the capacities grew, render it again.
    Retry,
    /// The render overflowed and the capacities are already at the device's limits.
    TooLarge,
}

/// Snapshot of the scratch sizing, for diagnostics and benchmarks.
#[derive(Clone, Copy, Debug)]
pub struct ScratchStats {
    /// Current capacities.
    pub sizes: BumpBufferSizes,
    /// Largest usage of each buffer over this renderer's life.
    pub peak_used: BumpBufferSizes,
    /// Bytes the current capacities take, apart from the per-tile command list block every
    /// target tile gets and the draw info sharing the binning buffer.
    pub bytes: u64,
    /// Renders done, overflowing ones included.
    pub renders: u64,
    /// Renders redone because they overflowed.
    pub retries: u64,
}

pub(crate) struct ScratchBudget {
    sizes: BumpBufferSizes,
    max: BumpBufferSizes,
    window_peak: BumpBufferSizes,
    window_renders: u32,
    peak_used: BumpBufferSizes,
    renders: u64,
    retries: u64,
}

impl ScratchBudget {
    /// `max_binding_bytes`: the device's largest storage buffer binding.
    pub(crate) fn new(max_binding_bytes: u64) -> Self {
        let per = |bytes: u64| u32::try_from(max_binding_bytes / bytes).unwrap_or(u32::MAX);
        // The binning and ptcl buffers also hold a prefix (draw info, the per-tile blocks)
        // whose size depends on the scene and target; leave it half the binding.
        let max = BumpBufferSizes {
            lines: per(LINE_BYTES),
            binning: per(WORD_BYTES) / 2,
            tiles: per(TILE_BYTES),
            seg_counts: per(size_of::<PathSegment>() as u64),
            ptcl: per(WORD_BYTES) / 2,
            blend: per(WORD_BYTES),
        };
        Self {
            sizes: zip(BASE, max, u32::min),
            max,
            window_peak: zero(),
            window_renders: 0,
            peak_used: zero(),
            renders: 0,
            retries: 0,
        }
    }

    pub(crate) fn sizes(&self) -> BumpBufferSizes {
        self.sizes
    }

    /// Replaces the capacities, e.g. to make the next render overflow.
    #[cfg(test)]
    pub(crate) fn force_sizes(&mut self, sizes: BumpBufferSizes) {
        self.sizes = sizes;
    }

    pub(crate) fn stats(&self) -> ScratchStats {
        ScratchStats {
            sizes: self.sizes,
            peak_used: self.peak_used,
            bytes: bytes(&self.sizes),
            renders: self.renders,
            retries: self.retries,
        }
    }

    /// Takes the counters a render with [`Self::sizes`] ended with and adjusts the sizes.
    pub(crate) fn record(&mut self, bump: &BumpAllocators) -> Verdict {
        self.renders += 1;
        let caps = self.sizes;
        if bump.fits(&caps) {
            let used = usage(bump);
            self.peak_used = zip(self.peak_used, used, u32::max);
            self.window_peak = zip(self.window_peak, used, u32::max);
            // Grow ahead of a scene that keeps getting busier (a stroke being drawn), so
            // the next frames do not have to be rendered twice.
            let mut next = zip(
                caps,
                used,
                |cap, n| {
                    if n > cap - cap / 4 { fit(n) } else { cap }
                },
            );
            self.window_renders += 1;
            if self.window_renders >= SHRINK_WINDOW {
                next = zip(next, self.window_peak, |cap, peak| {
                    let target = fit(peak);
                    if target <= cap / 2 { target } else { cap }
                });
                self.window_peak = zero();
                self.window_renders = 0;
            }
            self.sizes = zip(zip(next, BASE, u32::max), self.max, u32::min);
            return Verdict::Fit {
                resized: self.sizes != caps,
            };
        }

        // Counters of the stages that ran hold what they needed; the stages after the first
        // failure were skipped, so their buffers just double.
        let f = bump.failed;
        let ran = |skipped_after: u32| f & skipped_after == 0;
        let grow = |cap: u32, need: u32, complete: bool| {
            if !complete {
                cap.saturating_mul(2)
            } else if need > cap {
                fit(need)
            } else {
                cap
            }
        };
        let next = BumpBufferSizes {
            lines: grow(caps.lines, bump.lines, true),
            binning: grow(caps.binning, bump.binning, ran(STAGE_FLATTEN)),
            tiles: grow(caps.tiles, bump.tile, ran(STAGE_FLATTEN | STAGE_BINNING)),
            seg_counts: grow(
                caps.seg_counts,
                bump.seg_counts.max(bump.segments),
                ran(STAGE_FLATTEN | STAGE_BINNING | STAGE_TILE_ALLOC),
            ),
            ptcl: grow(
                caps.ptcl,
                bump.ptcl,
                ran(STAGE_FLATTEN | STAGE_BINNING | STAGE_TILE_ALLOC | STAGE_PATH_COUNT),
            ),
            blend: grow(
                caps.blend,
                bump.blend,
                ran(STAGE_FLATTEN | STAGE_BINNING | STAGE_TILE_ALLOC | STAGE_PATH_COUNT),
            ),
        };
        self.sizes = zip(next, self.max, u32::min);
        // A fresh window, so the grown sizes are not shrunk right back.
        self.window_peak = zero();
        self.window_renders = 0;
        if self.sizes == caps {
            Verdict::TooLarge
        } else {
            self.retries += 1;
            Verdict::Retry
        }
    }
}

/// What each buffer held at the end of a render that fit.
fn usage(bump: &BumpAllocators) -> BumpBufferSizes {
    BumpBufferSizes {
        lines: bump.lines,
        binning: bump.binning,
        tiles: bump.tile,
        seg_counts: bump.seg_counts.max(bump.segments),
        ptcl: bump.ptcl,
        blend: bump.blend,
    }
}

/// Capacity for a need of `n`: half again as much, rounded up to a power of two.
fn fit(n: u32) -> u32 {
    n.saturating_add(n / 2)
        .checked_next_power_of_two()
        .unwrap_or(u32::MAX)
}

fn bytes(s: &BumpBufferSizes) -> u64 {
    u64::from(s.lines) * LINE_BYTES
        + u64::from(s.binning) * WORD_BYTES
        + u64::from(s.tiles) * TILE_BYTES
        + u64::from(s.seg_counts) * SEG_BYTES
        + u64::from(s.ptcl) * WORD_BYTES
        + u64::from(s.blend) * WORD_BYTES
}

fn zero() -> BumpBufferSizes {
    BumpBufferSizes {
        lines: 0,
        binning: 0,
        tiles: 0,
        seg_counts: 0,
        ptcl: 0,
        blend: 0,
    }
}

fn zip(a: BumpBufferSizes, b: BumpBufferSizes, f: impl Fn(u32, u32) -> u32) -> BumpBufferSizes {
    BumpBufferSizes {
        lines: f(a.lines, b.lines),
        binning: f(a.binning, b.binning),
        tiles: f(a.tiles, b.tiles),
        seg_counts: f(a.seg_counts, b.seg_counts),
        ptcl: f(a.ptcl, b.ptcl),
        blend: f(a.blend, b.blend),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 128 MiB, `wgpu::Limits::default().max_storage_buffer_binding_size`.
    const LIMIT: u64 = 128 << 20;

    fn counters(lines: u32, tile: u32, seg_counts: u32, ptcl: u32) -> BumpAllocators {
        BumpAllocators {
            lines,
            binning: 100,
            tile,
            seg_counts,
            segments: seg_counts,
            ptcl,
            ..Default::default()
        }
    }

    #[test]
    fn starts_far_below_upstream() {
        let budget = ScratchBudget::new(LIMIT);
        // Upstream: 165 MiB of bump-allocated buffers for every renderer.
        assert!(budget.stats().bytes < 8 << 20, "{:?}", budget.stats());
    }

    #[test]
    fn fitting_render_keeps_sizes() {
        let mut budget = ScratchBudget::new(LIMIT);
        let before = budget.sizes();
        assert_eq!(
            budget.record(&counters(1000, 1000, 1000, 1000)),
            Verdict::Fit { resized: false }
        );
        assert_eq!(budget.sizes(), before);
    }

    #[test]
    fn overflow_grows_what_was_needed_and_doubles_skipped_stages() {
        let mut budget = ScratchBudget::new(LIMIT);
        let caps = budget.sizes();
        // Flatten overflowed: everything after binning was skipped and reported nothing.
        let bump = BumpAllocators {
            failed: STAGE_FLATTEN,
            lines: caps.lines * 3,
            ..Default::default()
        };
        assert_eq!(budget.record(&bump), Verdict::Retry);
        let grown = budget.sizes();
        assert!(grown.lines >= caps.lines * 3 + caps.lines * 3 / 2);
        assert_eq!(grown.tiles, caps.tiles * 2);
        assert_eq!(grown.ptcl, caps.ptcl * 2);
        assert!(bump.lines <= grown.lines);
    }

    #[test]
    fn overflow_of_a_late_stage_keeps_the_early_ones() {
        let mut budget = ScratchBudget::new(LIMIT);
        let caps = budget.sizes();
        let bump = BumpAllocators {
            failed: 0x10, // coarse
            ptcl: caps.ptcl + 1,
            ..counters(10, 10, 10, 0)
        };
        assert_eq!(budget.record(&bump), Verdict::Retry);
        let grown = budget.sizes();
        assert_eq!(grown.lines, caps.lines);
        assert_eq!(grown.tiles, caps.tiles);
        assert!(grown.ptcl > caps.ptcl + 1);
    }

    #[test]
    fn overflow_at_the_device_limit_gives_up() {
        let mut budget = ScratchBudget::new(LIMIT);
        let bump = BumpAllocators {
            failed: STAGE_FLATTEN,
            lines: u32::MAX,
            ..Default::default()
        };
        let mut verdicts = vec![];
        for _ in 0..40 {
            verdicts.push(budget.record(&bump));
        }
        assert_eq!(verdicts.last(), Some(&Verdict::TooLarge));
        assert!(u64::from(budget.sizes().lines) * LINE_BYTES <= LIMIT);
    }

    #[test]
    fn grows_ahead_when_nearly_full() {
        let mut budget = ScratchBudget::new(LIMIT);
        let caps = budget.sizes();
        let nearly = caps.lines - caps.lines / 8;
        assert_eq!(
            budget.record(&counters(nearly, 10, 10, 10)),
            Verdict::Fit { resized: true }
        );
        assert!(budget.sizes().lines > caps.lines);
    }

    #[test]
    fn shrinks_after_a_window_of_small_renders_but_not_below_base() {
        let mut budget = ScratchBudget::new(LIMIT);
        let big = BumpAllocators {
            failed: STAGE_FLATTEN,
            lines: 1 << 22,
            ..Default::default()
        };
        assert_eq!(budget.record(&big), Verdict::Retry);
        let grown = budget.sizes();
        let mut resized = 0;
        for _ in 0..SHRINK_WINDOW {
            if let Verdict::Fit { resized: true } = budget.record(&counters(10, 10, 10, 10)) {
                resized += 1;
            }
        }
        assert_eq!(resized, 1, "shrinks once, at the end of the window");
        let shrunk = budget.sizes();
        assert!(shrunk.lines < grown.lines);
        assert_eq!(shrunk, BASE);
    }

    #[test]
    fn steady_usage_settles() {
        let mut budget = ScratchBudget::new(LIMIT);
        let steady = counters(30_000, 20_000, 50_000, 100_000);
        let mut changes = 0;
        for _ in 0..10 * SHRINK_WINDOW {
            if budget.record(&steady) != (Verdict::Fit { resized: false }) {
                changes += 1;
            }
        }
        assert!(changes <= 2, "{changes} resizes for a steady scene");
        assert!(steady.fits(&budget.sizes()));
    }
}
