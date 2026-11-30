//! Singleton GPU (wgpu + vello + parley) rendering pipeline for Schim.

pub use vello::{kurbo, peniko, wgpu};

pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
