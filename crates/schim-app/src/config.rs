//! User configuration persistence (`~/Library/Application Support/Schim/config.toml`).

use std::fs;
use std::path::PathBuf;

use schim_core::{ColorFormat, ColorRgba, ShortcutConfig};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub default_color: ColorRgba,
    pub stroke_width: f32,
    pub color_format: ColorFormat,
    pub save_directory: PathBuf,
    #[serde(default = "default_recording_dir")]
    pub recording_directory: PathBuf,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
}

fn default_recording_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Movies").join("Schim")
}

impl Default for AppConfig {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        Self {
            default_color: ColorRgba::RED,
            stroke_width: 3.0,
            color_format: ColorFormat::Hex,
            save_directory: home.join("Pictures").join("Schim"),
            recording_directory: default_recording_dir(),
            shortcuts: ShortcutConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        home.join("Library")
            .join("Application Support")
            .join("Schim")
            .join("config.toml")
    }

    pub fn load_or_default() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(parsed) = toml::from_str::<Self>(&raw) {
                return parsed;
            }
        }
        Self::default()
    }

    pub fn load_strict() -> Result<Self, String> {
        let path = Self::config_path();
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("读取配置文件失败 ({}): {e}", path.display()))?;
        toml::from_str::<Self>(&raw).map_err(|e| format!("解析 config.toml 失败: {e}"))
    }

    pub fn ensure_exists_on_disk(&self) {
        let path = Self::config_path();
        if !path.exists() {
            self.save_best_effort();
        }
    }

    pub fn save_best_effort(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(serialized) = toml::to_string_pretty(self) {
            let _ = fs::write(path, serialized);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::{HotkeyBinding, ShortcutSlot};

    #[test]
    fn app_config_toml_roundtrip_with_custom_shortcuts() {
        let mut cfg = AppConfig::default();
        let f2: HotkeyBinding = "F2".parse().unwrap();
        let opt_p: HotkeyBinding = "Alt+P".parse().unwrap();
        cfg.shortcuts
            .try_set(ShortcutSlot::GlobalCapture, f2)
            .unwrap();
        cfg.shortcuts
            .try_set(ShortcutSlot::LocalPassthrough, opt_p)
            .unwrap();

        let serialized = toml::to_string_pretty(&cfg).expect("serialize AppConfig");
        let parsed: AppConfig = toml::from_str(&serialized).expect("deserialize AppConfig");
        assert_eq!(parsed.shortcuts, cfg.shortcuts);
        assert_eq!(parsed.shortcuts.global_capture, f2);
        assert_eq!(parsed.shortcuts.local_passthrough, opt_p);
    }
}
