//! Cross-platform standard configuration, screenshot, and recording directory resolution.

use std::path::{Path, PathBuf};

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

/// Returns the canonical per-OS application data directory:
/// - macOS: `~/Library/Application Support/Schim`
/// - Linux/other: `$XDG_DATA_HOME/schim` (fallback `~/.local/share/schim`)
pub fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("Schim")
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData/Roaming"))
            .join("Schim")
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".local").join("share"))
            .join("schim")
    }
}

/// Directory storing optional on-demand downloadable components inside [`app_data_dir`].
pub fn optional_components_dir() -> PathBuf {
    #[cfg(windows)]
    let base = default_log_dir().parent().unwrap().to_owned();
    #[cfg(not(windows))]
    let base = app_data_dir();
    base.join("components")
}

/// Tiny TOML state file recording the most recent in-app update version range and read flag.
pub fn post_update_record_path() -> PathBuf {
    app_data_dir().join("last_update.toml")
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
            .filter(|v| !v.is_empty())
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

/// Default directory for automatically saved screenshots (`<Home>/Pictures/Schim/AutoSave`).
pub fn default_auto_save_dir() -> PathBuf {
    default_save_dir().join("AutoSave")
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

/// Default log output directory (`~/Library/Logs/Schim` on macOS).
pub fn default_log_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home_dir().join("Library").join("Logs").join("Schim")
    }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData/Local"))
            .join("Schim/logs")
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".local").join("state"))
            .join("schim")
            .join("logs")
    }
}

/// Replaces a leading `$HOME` prefix with `~` for compact UI display.
pub fn pretty_display_path(path: &Path) -> String {
    let home = home_dir();
    if let Ok(rel) = path.strip_prefix(&home) {
        if rel.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}
