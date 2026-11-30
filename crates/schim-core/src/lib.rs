//! Platform-independent core domain models for Schim.

pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
