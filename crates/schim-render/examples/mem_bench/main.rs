//! Memory benchmark for the rendering pipeline (macOS).
//!
//! Replays what a user does in the app — capture on two displays with annotations (incl.
//! mosaic and blur), copy the selection, pin it, close it, open the settings window, close
//! everything — three times, and prints the process physical footprint (what Activity
//! Monitor shows) after each stage, with how vello's scratch buffers were sized. Window
//! surfaces are simulated with offscreen textures, so no Screen Recording permission or
//! window server is needed.
//!
//! ```sh
//! cargo run --release -p schim-render --example mem_bench
//! # Unconfirmed selection, window snap and dragging. Per-frame CSV, no desktop access.
//! SCHIM_BENCH_FRAMES=48 cargo run --release -p schim-render --example mem_bench -- --preview
//! # vello's upstream fixed scratch buffers, for comparison:
//! SCHIM_VELLO_SCRATCH=fixed cargo run --release -p schim-render --example mem_bench
//! ```

#[cfg(target_os = "macos")]
mod macos;

fn main() {
    #[cfg(target_os = "macos")]
    macos::run();
    #[cfg(not(target_os = "macos"))]
    eprintln!("mem_bench reads the macOS phys_footprint and only runs on macOS");
}
