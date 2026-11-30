//! Platform Abstraction Layer (PAL) for Schim.

pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
