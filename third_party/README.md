# Patched third-party crates

Wired in through `[patch.crates-io]` in the workspace `Cargo.toml`, and excluded from the
workspace so `cargo test --workspace` does not run their suites.

## vello, vello_encoding, vello_shaders 0.12.0

Copied from the crates.io packages (upstream `linebender/vello`, commit
`b7e8f523b45c07a5edb806bb7241ef5afe34a882`, `research/` directory), minus `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.lock` and `Cargo.toml.orig`. Every change is marked
`Schim patch`; the commit after the one that added the pristine copies holds them all.

### Why

vello 0.12 gives every render the same bump-allocated scratch buffers, sized by constants
in `vello_encoding/src/config.rs` (`BufferSizes::new`): lines, tiles, segment counts and
segments `1 << 21` each, ptcl `1 << 23`, blend spill `1 << 20`, binning `1 << 18`, about
165 MiB in all, whatever the scene. The renderer keeps them pooled for its lifetime, so they
stayed resident while any Schim window was open (`Owned physical footprint (unmapped)
(graphics)` in `footprint`). Our scenes use a few percent of that (see
`crates/schim-render/src/scratch.rs`). 0.12.0 is the latest vello on crates.io, so there is
no release to upgrade to, and the `robust` bump readback it sketches is only wired up for its
debug layers.

### What changed

- `vello_encoding/src/config.rs`: `BumpBufferSizes` (capacities of the bump-allocated
  buffers), `BumpAllocators::fits`, `BufferSizes::with_bump_sizes` and
  `RenderConfig::with_bump_sizes`. The segment buffer gets as many elements as the segment
  count buffer (coarse never allocates more segments than path_count counted), the ptcl
  buffer gets each target tile's fixed 64-word block plus the requested words, and
  `BumpBufferSizes::MIN` keeps the binning and ptcl buffers large enough for the writes a
  failed allocation still makes at offset 0. `RenderConfig::new` behaves as before.
- `vello/src/render.rs`: `Render::render_encoding_coarse_sized`, which takes the sizes and
  downloads the bump buffer.
- `vello/src/lib.rs`: `Renderer::render_to_texture_sized` submits the coarse stages, waits
  for them and reads the bump counters back, then submits the fine stage without waiting
  (it draws nothing when an allocation failed, so the target is left untouched and the
  caller renders again with larger sizes). `Renderer::purge_buffer_pool` and
  `Renderer::pooled_buffer_bytes` let the caller drop pooled buffers of old sizes.
- `vello/src/wgpu_engine.rs`: the pool helpers behind those two.
- `vello_shaders/shader/tile_alloc.wgsl`: when a workgroup's tile allocation fails, its
  offset is reset to 0 but the zeroing loop still wrote its whole tile count from there:
  past the end of the buffer whenever one workgroup alone needed more tiles than the
  buffer holds. vello compiles its shaders without bounds checks, so that was an
  out-of-bounds GPU write (reachable upstream too, with enough full-screen paths among 256
  draw objects). The loop now skips a failed allocation; later stages skip the frame anyway.

The other bump-allocated buffers were checked for the same problem: flatten and path_count
check every write, binning and ptcl fall back to at most 256 entries / one 256-word block
at offset 0 (covered by `BumpBufferSizes::MIN`), and path_tiling, backdrop and fine do not
run after a failure.

### Updating or dropping

To move to a newer vello, diff its `BufferSizes::new` and the shaders against these copies:
if it sizes the buffers itself (or wires up robust dynamic memory), drop the patch and
`crates/schim-render/src/scratch.rs`; otherwise re-apply the `Schim patch` hunks onto the
new release. `SCHIM_VELLO_SCRATCH=fixed` makes Schim render with upstream's fixed sizes,
for comparison or as a fallback.
