//! User configuration persistence (`~/Library/Application Support/Schim/config.toml`).

use std::fs;
use std::path::PathBuf;

use schim_core::{ColorFormat, ColorRgba};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub default_color: ColorRgba,
    pub stroke_width: f32,
    pub color_format: ColorFormat,
    pub save_directory: PathBuf,
    #[serde(default = "default_recording_dir")]
    pub recording_directory: PathBuf,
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
