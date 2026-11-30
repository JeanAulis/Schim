//! Cross-platform standard configuration, screenshot, and recording directory resolution.

use std::path::PathBuf;

fn home_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile);
        }
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// Returns the canonical per-OS path for `config.toml`:
/// - macOS: `~/Library/Application Support/Schim/config.toml`
/// - Windows: `%APPDATA%\Schim\config.toml`
/// - Linux/other: `$XDG_CONFIG_HOME/schim/config.toml`
pub fn config_file_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("Schim")
            .join("config.toml")
    }
    #[cfg(target_os = "windows")]
    {
        let app_data = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"));
        app_data.join("Schim").join("config.toml")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let cfg_root = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".config"));
        cfg_root.join("schim").join("config.toml")
    }
}

/// Default PNG screenshot output directory (`<Home>/Pictures/Schim`).
pub fn default_save_dir() -> PathBuf {
    home_dir().join("Pictures").join("Schim")
}

/// Default screen recording output directory (`Movies/Schim` on macOS, `Videos/Schim` elsewhere).
pub fn default_recording_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home_dir().join("Movies").join("Schim")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home_dir().join("Videos").join("Schim")
    }
}
