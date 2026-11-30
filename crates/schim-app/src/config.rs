//! User configuration persistence via `schim_pal::paths::config_file_path()`.

use std::fs;
use std::path::PathBuf;

use schim_core::i18n::{self, fill};
use schim_core::{ColorFormat, ColorRgba, Language, ShortcutConfig};
use schim_pal::paths::{config_file_path, default_recording_dir, default_save_dir};
use schim_pal::platform::preferred_languages;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// UI language: `"auto"` (follow the system), `"zh-Hans"` or `"en"`.
    pub language: Language,
    pub default_color: ColorRgba,
    pub stroke_width: f32,
    pub color_format: ColorFormat,
    #[serde(default = "default_save_dir")]
    pub save_directory: PathBuf,
    #[serde(default = "default_recording_dir")]
    pub recording_directory: PathBuf,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: Language::Auto,
            default_color: ColorRgba::RED,
            stroke_width: 3.0,
            color_format: ColorFormat::Hex,
            save_directory: default_save_dir(),
            recording_directory: default_recording_dir(),
            shortcuts: ShortcutConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        config_file_path()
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
        let t = i18n::t();
        let raw = fs::read_to_string(&path)
            .map_err(|e| fill(t.config_read_failed, &[&path.display(), &e]))?;
        toml::from_str::<Self>(&raw).map_err(|e| fill(t.config_parse_failed, &[&e]))
    }

    /// Resolves `language` against the system and activates that string catalog.
    pub fn apply_language(&self) {
        i18n::set_locale(self.language.resolve(&preferred_languages()));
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
