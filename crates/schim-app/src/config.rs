//! User configuration persistence via `schim_pal::paths::config_file_path()`.

pub mod services;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

use schim_core::i18n;
use schim_core::settings::MenuBarClick;
use schim_core::{
    AutoSaveCleanupMode, AutoSaveRetention, ColorFormat, ColorRgba, DEFAULT_JPEG_QUALITY,
    GpuPowerPreference, Language, LogLevel, OcrAccuracy, RecordingFormatPref,
    ScreenshotExportOptions, ScreenshotFormat, ScrollCaptureQuality, ScrollCaptureRateMode,
    ScrollCaptureSpeed, SettingsCategory, ShortcutConfig, ThemeMode,
};
use schim_pal::paths::{
    config_file_path, default_auto_save_dir, default_log_dir, default_recording_dir,
    default_save_dir,
};
use schim_pal::platform::preferred_languages;
use serde::{Deserialize, Serialize};

/// Startup-only preferences that require an app restart when modified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootSnapshot {
    pub show_in_dock: bool,
    pub gpu_power_preference: GpuPowerPreference,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogConfig {
    pub level: LogLevel,
    pub file_enabled: bool,
    pub retention_days: u32,
    pub max_file_size_kb: u32,
    #[serde(default = "default_log_dir")]
    pub directory: PathBuf,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            file_enabled: true,
            retention_days: 7,
            max_file_size_kb: 512,
            directory: default_log_dir(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoSaveConfig {
    pub enabled: bool,
    #[serde(default = "default_auto_save_dir")]
    pub directory: PathBuf,
    pub retention: AutoSaveRetention,
    pub cleanup_mode: AutoSaveCleanupMode,
}

impl Default for AutoSaveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            directory: default_auto_save_dir(),
            retention: AutoSaveRetention::SevenDays,
            cleanup_mode: AutoSaveCleanupMode::Auto,
        }
    }
}

fn default_jpeg_quality() -> u8 {
    DEFAULT_JPEG_QUALITY
}

fn default_copy_recording_to_clipboard() -> bool {
    schim_core::recording::DEFAULT_COPY_RECORDING_TO_CLIPBOARD
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// UI language: `"auto"` (follow the system), `"zh-Hans"` or `"en"`.
    pub language: Language,
    /// Settings window color theme: `"system"`, `"light"`, or `"dark"`.
    #[serde(default)]
    pub theme: ThemeMode,
    pub menu_bar_click: MenuBarClick,
    /// Whether Schim appears in the macOS Dock (`ActivationPolicy::Regular` vs `Accessory`).
    pub show_in_dock: bool,
    /// `wgpu` adapter power preference (`"high-performance"` or `"low-power"`).
    pub gpu_power_preference: GpuPowerPreference,
    /// The active service remains in the historical slot, other entries are inactive.
    pub translation: crate::translate::Config,
    pub translation_services: Vec<crate::translate::Config>,
    pub service_config_version: u8,
    /// A failed migration must not allow automatic saves to destroy the original.
    #[serde(skip)]
    pub storage_error: bool,
    pub network_proxy: schim_core::network::NetworkProxy,
    /// Silently check GitHub Releases on launch.
    pub auto_check_updates: bool,
    /// Automatic update check frequency.
    #[serde(default)]
    pub update_check_frequency: schim_core::UpdateCheckFrequency,
    /// Runtime metadata for update scheduling, preserved across page and full resets.
    #[serde(default)]
    pub last_update_check_epoch_secs: Option<u64>,
    /// Include pre-release builds when checking for updates.
    pub include_prereleases: bool,
    pub default_color: ColorRgba,
    pub stroke_width: f32,
    pub color_format: ColorFormat,
    pub ocr_accuracy: OcrAccuracy,
    #[serde(default)]
    pub scroll_capture_rate_mode: ScrollCaptureRateMode,
    #[serde(default)]
    pub scroll_capture_speed: ScrollCaptureSpeed,
    #[serde(default)]
    pub scroll_capture_quality: ScrollCaptureQuality,
    #[serde(default)]
    pub screenshot_format: ScreenshotFormat,
    #[serde(default = "default_jpeg_quality")]
    pub jpeg_quality: u8,
    /// Whether standard screenshots include the OS mouse cursor (scrolling capture always hides it).
    #[serde(default)]
    pub show_capture_cursor: bool,
    /// Preserve the single-click window selection of earlier versions.
    pub window_snap: bool,
    #[serde(default = "default_save_dir")]
    pub save_directory: PathBuf,
    #[serde(default = "default_recording_dir")]
    pub recording_directory: PathBuf,
    pub capture_delay: u8,
    pub record_delay: u8,
    pub default_recording_format: RecordingFormatPref,
    pub mp4: schim_core::recording::Mp4Settings,
    pub mp4_fps: u32,
    pub gif_fps: u32,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    #[serde(default = "default_copy_recording_to_clipboard")]
    pub copy_recording_to_clipboard: bool,
    #[serde(default)]
    pub auto_save: AutoSaveConfig,
    #[serde(default)]
    pub shortcuts: ShortcutConfig,
    #[serde(default)]
    pub logging: LogConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: Language::Auto,
            theme: ThemeMode::System,
            menu_bar_click: MenuBarClick::default(),
            show_in_dock: false,
            gpu_power_preference: GpuPowerPreference::HighPerformance,
            translation: Default::default(),
            translation_services: Vec::new(),
            service_config_version: 1,
            storage_error: false,
            network_proxy: Default::default(),
            auto_check_updates: true,
            update_check_frequency: schim_core::UpdateCheckFrequency::OnLaunch,
            last_update_check_epoch_secs: None,
            include_prereleases: false,
            default_color: ColorRgba::RED,
            stroke_width: 3.0,
            color_format: ColorFormat::Hex,
            ocr_accuracy: OcrAccuracy::Accurate,
            scroll_capture_rate_mode: ScrollCaptureRateMode::Auto,
            scroll_capture_speed: ScrollCaptureSpeed::Standard,
            scroll_capture_quality: ScrollCaptureQuality::Original,
            screenshot_format: ScreenshotFormat::Png,
            jpeg_quality: DEFAULT_JPEG_QUALITY,
            show_capture_cursor: false,
            window_snap: true,
            save_directory: default_save_dir(),
            recording_directory: default_recording_dir(),
            capture_delay: 0,
            record_delay: 0,
            default_recording_format: RecordingFormatPref::Mp4,
            mp4: Default::default(),
            mp4_fps: 60,
            gif_fps: 10,
            capture_system_audio: true,
            capture_microphone: false,
            copy_recording_to_clipboard: default_copy_recording_to_clipboard(),
            auto_save: AutoSaveConfig::default(),
            shortcuts: ShortcutConfig::default(),
            logging: LogConfig::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum ConfigChange {
    Undo,
    Reload,
    Edit,
    ServicesSaved,
    ResetPage(SettingsCategory),
    ResetAll,
}

impl AppConfig {
    pub fn reset_page(&mut self, page: SettingsCategory) {
        self.restore_page(page, Self::default());
    }

    pub fn restore_page(&mut self, page: SettingsCategory, source: Self) {
        match page {
            SettingsCategory::General => {
                self.language = source.language;
                self.theme = source.theme;
                self.show_in_dock = source.show_in_dock;
                self.menu_bar_click = source.menu_bar_click;
                self.gpu_power_preference = source.gpu_power_preference;
                self.auto_check_updates = source.auto_check_updates;
                self.update_check_frequency = source.update_check_frequency;
                self.include_prereleases = source.include_prereleases;
            }
            SettingsCategory::Proxy => self.network_proxy = source.network_proxy,
            SettingsCategory::Translation => {
                self.translation = source.translation;
                self.translation_services = source.translation_services;
            }
            SettingsCategory::Capture => {
                self.default_color = source.default_color;
                self.stroke_width = source.stroke_width;
                self.color_format = source.color_format;
                self.ocr_accuracy = source.ocr_accuracy;
                self.scroll_capture_rate_mode = source.scroll_capture_rate_mode;
                self.scroll_capture_speed = source.scroll_capture_speed;
                self.scroll_capture_quality = source.scroll_capture_quality;
                self.screenshot_format = source.screenshot_format;
                self.jpeg_quality = source.jpeg_quality;
                self.capture_delay = source.capture_delay;
                self.show_capture_cursor = source.show_capture_cursor;
                self.window_snap = source.window_snap;
                self.auto_save = source.auto_save;
            }
            SettingsCategory::Recording => {
                self.save_directory = source.save_directory;
                self.record_delay = source.record_delay;
                self.recording_directory = source.recording_directory;
                self.default_recording_format = source.default_recording_format;
                self.mp4 = source.mp4;
                self.mp4_fps = source.mp4_fps;
                self.gif_fps = source.gif_fps;
                self.capture_system_audio = source.capture_system_audio;
                self.capture_microphone = source.capture_microphone;
                self.copy_recording_to_clipboard = source.copy_recording_to_clipboard;
            }
            SettingsCategory::Shortcuts => {
                self.shortcuts = source.shortcuts;
            }
            SettingsCategory::Logs => {
                self.logging = source.logging;
            }
        }
    }

    pub fn config_path() -> PathBuf {
        config_file_path()
    }

    pub fn load_or_default() -> Self {
        services::load(&Self::config_path(), false).unwrap_or_else(|_| Self::blocked())
    }

    fn blocked() -> Self {
        // Fail closed. Do not initiate requests or auto-save over a broken
        // migration. The explicit manual frequency also disables the scheduler.
        let mut cfg = Self {
            storage_error: true,
            auto_check_updates: false,
            update_check_frequency: schim_core::UpdateCheckFrequency::Manual,
            ..Self::default()
        };
        cfg.network_proxy.mode = schim_core::network::ProxyMode::Custom;
        cfg
    }

    pub fn load_strict() -> Result<Self, String> {
        services::load(&Self::config_path(), true).map_err(str::to_owned)
    }

    /// Clamps numeric fields into safe runtime ranges after loading from disk.
    pub fn sanitize(&mut self) {
        if self.menu_bar_click == MenuBarClick::Unknown {
            self.menu_bar_click = MenuBarClick::default();
        }
        for service in std::iter::once(&mut self.translation).chain(&mut self.translation_services)
        {
            if service.target >= crate::translate::LANG.len() {
                service.target = 0;
            }
            if service.engine >= schim_core::translation::PROVIDERS.len() {
                service.engine = 0;
            }
        }
        if !schim_core::settings::DELAYS.contains(&self.capture_delay) {
            self.capture_delay = 0;
        }
        if !schim_core::settings::DELAYS.contains(&self.record_delay) {
            self.record_delay = 0;
        }
        self.scroll_capture_quality = self.scroll_capture_quality.normalized();
        if !self.stroke_width.is_finite() {
            self.stroke_width = 3.0;
        } else {
            self.stroke_width = self.stroke_width.clamp(1.0, 24.0);
        }
        self.jpeg_quality = self.jpeg_quality.clamp(1, 100);
        self.mp4_fps = self.mp4_fps.clamp(1, 120);
        self.gif_fps = self.gif_fps.clamp(1, 30);
        if !schim_core::LOG_RETENTION_DAYS.contains(&self.logging.retention_days) {
            self.logging.retention_days = LogConfig::default().retention_days;
        }
        self.logging.max_file_size_kb = self.logging.max_file_size_kb.clamp(64, 16384);
        self.auto_save.retention = self.auto_save.retention.sanitized();
        self.auto_save.cleanup_mode = self.auto_save.cleanup_mode.sanitized();
        if self.auto_save.directory.as_os_str().is_empty() {
            self.auto_save.directory = default_auto_save_dir();
        }
        for slot in self.shortcuts.sanitize() {
            tracing::warn!(?slot, "unsupported or conflicting shortcut reassigned");
        }
    }

    pub fn screenshot_export_options(&self) -> ScreenshotExportOptions {
        ScreenshotExportOptions::new(self.screenshot_format, self.jpeg_quality)
    }

    pub fn boot_snapshot(&self) -> BootSnapshot {
        BootSnapshot {
            show_in_dock: self.show_in_dock,
            gpu_power_preference: self.gpu_power_preference,
        }
    }

    pub fn needs_restart_since(&self, boot: &BootSnapshot) -> bool {
        self.show_in_dock != boot.show_in_dock
            || self.gpu_power_preference != boot.gpu_power_preference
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

    pub fn backup(&self, dir: &std::path::Path) -> std::io::Result<PathBuf> {
        // Never copy raw, externally edited TOML or legacy plaintext into a backup.
        let serialized = self.serialized()?;
        let stamp = schim_pal::platform::local_timestamp_now()
            .replace(['-', ':'], "")
            .replace(' ', "-");
        let target = dir.join(format!("schim-config-{stamp}.toml"));
        let mut file = fs::File::create_new(&target)?;
        if let Err(err) = file.write_all(serialized.as_bytes()) {
            drop(file);
            let _ = fs::remove_file(&target);
            return Err(err);
        }
        Ok(target)
    }

    pub fn save_best_effort(&self) {
        let _ = self.save();
    }

    pub fn save(&self) -> std::io::Result<()> {
        let result = self.save_to(&Self::config_path());
        if let Err(ref e) = result {
            tracing::error!(reason=?e.kind(), "settings save failed");
        } else {
            tracing::debug!(mode=?self.network_proxy.mode, provider=self.translation.engine, "settings saved");
        }
        result
    }

    fn serialized(&self) -> std::io::Result<String> {
        if self.storage_error || !self.safe_to_persist() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                i18n::t().storage_blocked,
            ));
        }
        toml::to_string_pretty(self).map_err(|_| std::io::Error::other(i18n::t().tr_save_failed))
    }

    fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        atomic_write(path, &self.serialized()?)
    }
}

/// Write on the same filesystem and replace only after the new file is durable.
fn atomic_write(path: &std::path::Path, data: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let nonce = schim_pal::platform::credentials::new_id()
        .map_err(|_| std::io::Error::other(i18n::t().tr_save_failed))?;
    let temp = path.with_extension(format!("{nonce}.tmp"));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        file.write_all(data.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_migration_never_schedules_updates_or_writes_defaults() {
        let cfg = AppConfig::blocked();
        assert_eq!(cfg.update_check_frequency.min_interval_secs(), None);
        assert!(!cfg.auto_check_updates);
        assert!(cfg.serialized().is_err());
        assert_eq!(
            cfg.network_proxy.mode,
            schim_core::network::ProxyMode::Custom
        );
        assert!(cfg.network_proxy.address().is_empty());
    }

    #[test]
    fn countdown_defaults_and_resets_are_isolated() {
        let mut cfg: AppConfig = toml::from_str("").unwrap();
        assert_eq!((cfg.capture_delay, cfg.record_delay), (0, 0));
        cfg.capture_delay = 3;
        cfg.record_delay = 10;
        let mut loaded: AppConfig = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        loaded.reset_page(SettingsCategory::Capture);
        assert_eq!((loaded.capture_delay, loaded.record_delay), (0, 10));
        loaded.restore_page(SettingsCategory::Capture, cfg);
        loaded.reset_page(SettingsCategory::Recording);
        assert_eq!((loaded.capture_delay, loaded.record_delay), (3, 0));
        loaded.capture_delay = 253;
        loaded.sanitize();
        assert_eq!(loaded.capture_delay, 0);
    }

    #[test]
    fn menu_click_compatibility() {
        for raw in ["", "menu_bar_click = 'future'"] {
            let mut cfg: AppConfig = toml::from_str(raw).unwrap();
            cfg.sanitize();
            assert_eq!(cfg.menu_bar_click, MenuBarClick::Capture);
        }
        for menu_bar_click in MenuBarClick::ALL {
            let cfg = AppConfig {
                menu_bar_click,
                ..Default::default()
            };
            assert_eq!(
                toml::from_str::<AppConfig>(&toml::to_string(&cfg).unwrap())
                    .unwrap()
                    .menu_bar_click,
                menu_bar_click
            );
        }
    }
    #[test]
    fn menu_click_settings_survives_restore_and_resets_to_capture() {
        let cfg = AppConfig {
            menu_bar_click: MenuBarClick::OpenSettings,
            ..Default::default()
        };
        let backup = toml::to_string_pretty(&cfg).unwrap();
        assert!(backup.contains("menu_bar_click = \"open-settings\""));
        let mut restored: AppConfig = toml::from_str(&backup).unwrap();
        restored.sanitize();
        assert_eq!(restored.menu_bar_click, MenuBarClick::OpenSettings);

        restored.reset_page(SettingsCategory::Capture);
        assert_eq!(restored.menu_bar_click, MenuBarClick::OpenSettings);
        restored.reset_page(SettingsCategory::General);
        assert_eq!(restored.menu_bar_click, MenuBarClick::Capture);
        restored.restore_page(SettingsCategory::General, cfg);
        assert_eq!(restored.menu_bar_click, MenuBarClick::OpenSettings);
        assert_eq!(AppConfig::default().menu_bar_click, MenuBarClick::Capture);
    }

    #[test]
    fn undo_page_preserves_later_edits() {
        let mut cfg = AppConfig {
            stroke_width: 8.,
            show_capture_cursor: true,
            ..Default::default()
        };
        let old = cfg.clone();
        cfg.reset_page(SettingsCategory::Capture);
        assert!(!cfg.show_capture_cursor);
        cfg.gif_fps = 15;
        cfg.save_directory = PathBuf::from("later");
        cfg.restore_page(SettingsCategory::Capture, old);
        assert_eq!(cfg.stroke_width, 8.);
        assert!(cfg.show_capture_cursor);
        assert_eq!(cfg.gif_fps, 15);
        assert_eq!(cfg.save_directory, PathBuf::from("later"));
        let before = cfg.clone();
        cfg.reset_page(SettingsCategory::Recording);
        assert_ne!(cfg.save_directory, before.save_directory);
        cfg.restore_page(SettingsCategory::Recording, before);
        assert_eq!(cfg.save_directory, PathBuf::from("later"));
    }

    #[test]
    fn future_proxy_mode_preserves_config() {
        let mut cfg: AppConfig = toml::from_str(
            "jpeg_quality=73\n[network_proxy]\nmode='future'\naddress=' http://host:80 '",
        )
        .unwrap();
        cfg.sanitize();
        assert_eq!(cfg.jpeg_quality, 73);
        assert_eq!(
            cfg.network_proxy.mode,
            schim_core::network::ProxyMode::System
        );
        assert_eq!(cfg.network_proxy.address(), "http://host:80");
    }

    #[test]
    fn page_resets_are_isolated() {
        let mut cfg = AppConfig {
            network_proxy: schim_core::network::NetworkProxy::custom("http://host:80").unwrap(),
            show_in_dock: true,
            auto_check_updates: false,
            update_check_frequency: schim_core::UpdateCheckFrequency::Manual,
            include_prereleases: true,
            last_update_check_epoch_secs: Some(123),
            screenshot_format: ScreenshotFormat::Jpeg,
            jpeg_quality: 75,
            show_capture_cursor: true,
            stroke_width: 8.,
            gif_fps: 15,
            copy_recording_to_clipboard: false,
            ..Default::default()
        };
        cfg.logging.file_enabled = false;
        cfg.shortcuts.capture_copy = cfg.shortcuts.capture_save;
        let defaults = AppConfig::default();
        for page in SettingsCategory::ALL {
            let mut reset = cfg.clone();
            reset.reset_page(page);
            assert_eq!(reset.last_update_check_epoch_secs, Some(123));
            let export = if page == SettingsCategory::Capture {
                &defaults
            } else {
                &cfg
            };
            assert_eq!(reset.screenshot_format, export.screenshot_format);
            assert_eq!(reset.jpeg_quality, export.jpeg_quality);
            assert_eq!(reset.show_capture_cursor, export.show_capture_cursor);
            let expected = if page == SettingsCategory::General {
                &defaults
            } else {
                &cfg
            };
            assert_eq!(
                reset.update_check_frequency,
                expected.update_check_frequency
            );
            assert_eq!(
                reset.network_proxy,
                if page == SettingsCategory::Proxy {
                    defaults.network_proxy.clone()
                } else {
                    cfg.network_proxy.clone()
                }
            );
            assert_eq!(reset.auto_check_updates, expected.auto_check_updates);
            assert_eq!(reset.include_prereleases, expected.include_prereleases);
            assert_eq!(
                reset.show_in_dock == defaults.show_in_dock,
                page == SettingsCategory::General
            );
            assert_eq!(
                reset.stroke_width == defaults.stroke_width,
                page == SettingsCategory::Capture
            );
            assert_eq!(
                reset.gif_fps == defaults.gif_fps,
                page == SettingsCategory::Recording
            );
            assert_eq!(
                reset.copy_recording_to_clipboard == defaults.copy_recording_to_clipboard,
                page == SettingsCategory::Recording
            );
            assert_eq!(
                reset.shortcuts == defaults.shortcuts,
                page == SettingsCategory::Shortcuts
            );
            assert_eq!(
                reset.logging == defaults.logging,
                page == SettingsCategory::Logs
            );
        }
    }
    use schim_core::{HotkeyBinding, ShortcutSlot};

    #[test]
    fn app_config_toml_roundtrip_with_all_fields() {
        let mut cfg = AppConfig::default();
        let f2: HotkeyBinding = "F2".parse().unwrap();
        let opt_p: HotkeyBinding = "Alt+P".parse().unwrap();
        cfg.shortcuts
            .try_set(ShortcutSlot::GlobalCapture, f2)
            .unwrap();
        cfg.shortcuts
            .try_set(ShortcutSlot::LocalPassthrough, opt_p)
            .unwrap();
        cfg.language = Language::En;
        cfg.theme = ThemeMode::Light;
        cfg.show_in_dock = true;
        cfg.gpu_power_preference = GpuPowerPreference::LowPower;
        cfg.auto_check_updates = false;
        cfg.include_prereleases = true;
        cfg.default_color = ColorRgba::BLUE;
        cfg.stroke_width = 5.0;
        cfg.color_format = ColorFormat::Oklch;
        cfg.ocr_accuracy = OcrAccuracy::Fast;
        cfg.screenshot_format = ScreenshotFormat::Jpeg;
        cfg.jpeg_quality = 75;
        cfg.show_capture_cursor = true;
        cfg.default_recording_format = RecordingFormatPref::Gif;
        cfg.mp4_fps = 30;
        cfg.mp4.quality = schim_core::recording::Quality::High;
        cfg.gif_fps = 15;
        cfg.capture_system_audio = false;
        cfg.capture_microphone = true;
        cfg.copy_recording_to_clipboard = false;
        cfg.logging.level = LogLevel::Debug;
        cfg.logging.file_enabled = false;
        cfg.logging.retention_days = 14;
        cfg.logging.max_file_size_kb = 1024;

        let serialized = toml::to_string_pretty(&cfg).expect("serialize AppConfig");
        let parsed: AppConfig = toml::from_str(&serialized).expect("deserialize AppConfig");
        assert_eq!(parsed.shortcuts, cfg.shortcuts);
        assert_eq!(parsed.language, Language::En);
        assert_eq!(parsed.theme, ThemeMode::Light);
        assert!(parsed.show_in_dock);
        assert_eq!(parsed.gpu_power_preference, GpuPowerPreference::LowPower);
        assert!(!parsed.auto_check_updates);
        assert!(parsed.include_prereleases);
        assert_eq!(parsed.default_color, ColorRgba::BLUE);
        assert!((parsed.stroke_width - 5.0).abs() < f32::EPSILON);
        assert_eq!(parsed.color_format, ColorFormat::Oklch);
        assert_eq!(parsed.ocr_accuracy, OcrAccuracy::Fast);
        assert_eq!(parsed.screenshot_format, ScreenshotFormat::Jpeg);
        assert_eq!(parsed.jpeg_quality, 75);
        assert!(parsed.show_capture_cursor);
        assert_eq!(parsed.default_recording_format, RecordingFormatPref::Gif);
        assert_eq!(parsed.mp4_fps, 30);
        assert_eq!(parsed.mp4, cfg.mp4);
        assert_eq!(parsed.gif_fps, 15);
        assert!(!parsed.capture_system_audio);
        assert!(parsed.capture_microphone);
        assert!(!parsed.copy_recording_to_clipboard);
        assert_eq!(parsed.logging, cfg.logging);
    }

    #[test]
    fn window_snap_migrates_and_resets_only_with_capture() {
        let mut cfg: AppConfig = toml::from_str("jpeg_quality = 72").unwrap();
        assert!(cfg.window_snap);
        cfg.window_snap = false;
        let mut cfg: AppConfig = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert!(!cfg.window_snap);
        cfg.restore_page(SettingsCategory::General, AppConfig::default());
        assert!(!cfg.window_snap);
        cfg.restore_page(SettingsCategory::Capture, AppConfig::default());
        assert!(cfg.window_snap);
    }

    #[test]
    fn legacy_minimal_config_parses_with_defaults() {
        let legacy = r#"
language = "zh-Hans"
stroke_width = 99.0

[shortcuts]
global_capture = "Cmd+Shift+A"
"#;
        let mut parsed: AppConfig = toml::from_str(legacy).expect("parse legacy config");
        assert_eq!(parsed.mp4, Default::default());
        parsed.sanitize();
        assert_eq!(parsed.language, Language::ZhHans);
        assert_eq!(parsed.theme, ThemeMode::System);
        assert!((parsed.stroke_width - 24.0).abs() < f32::EPSILON);
        assert!(!parsed.show_in_dock);
        assert!(parsed.auto_check_updates);
        assert!(!parsed.include_prereleases);
        assert_eq!(parsed.ocr_accuracy, OcrAccuracy::Accurate);
        assert_eq!(parsed.screenshot_format, ScreenshotFormat::Png);
        assert_eq!(parsed.jpeg_quality, DEFAULT_JPEG_QUALITY);
        assert!(!parsed.show_capture_cursor);
        assert!(parsed.copy_recording_to_clipboard);
        assert_eq!(parsed.logging.level, LogLevel::Info);
        assert_eq!(parsed.logging.retention_days, 7);
        assert_eq!(parsed.logging.max_file_size_kb, 512);
        // After-capture actions missing from older files keep today's keys.
        let default_save = if cfg!(windows) { "Ctrl+S" } else { "Cmd+S" };
        assert_eq!(parsed.shortcuts.capture_copy, "Enter".parse().unwrap());
        assert_eq!(parsed.shortcuts.capture_save, default_save.parse().unwrap());
        assert_eq!(parsed.shortcuts.capture_cancel, "Escape".parse().unwrap());
        assert_eq!(parsed.shortcuts.local_pin, "T".parse().unwrap());
        assert_eq!(parsed.shortcuts.local_ocr, "O".parse().unwrap());
        assert_eq!(
            parsed.shortcuts.global_toggle_cursor,
            "Option+Shift+M".parse().unwrap()
        );
    }

    #[test]
    fn mouse_gesture_shortcuts_roundtrip_through_config_toml() {
        let mut cfg = AppConfig::default();
        let set = |cfg: &mut AppConfig, slot, raw: &str| {
            cfg.shortcuts
                .try_set(slot, raw.parse().unwrap())
                .expect("bind gesture");
        };
        set(&mut cfg, ShortcutSlot::CaptureCopy, "DoubleClickLeft");
        set(&mut cfg, ShortcutSlot::LocalPin, "Cmd+MouseMiddle");
        set(&mut cfg, ShortcutSlot::CaptureCancel, "DoubleClickRight");

        let serialized = toml::to_string_pretty(&cfg).expect("serialize");
        assert!(serialized.contains("capture_copy = \"DoubleClickLeft\""));
        assert!(serialized.contains("local_pin = \"Cmd+MouseMiddle\""));
        assert!(serialized.contains("capture_cancel = \"DoubleClickRight\""));

        let mut parsed: AppConfig = toml::from_str(&serialized).expect("deserialize");
        parsed.sanitize();
        assert_eq!(parsed.shortcuts, cfg.shortcuts);
    }

    #[test]
    fn sanitize_drops_hand_edited_gestures_on_key_only_slots() {
        let edited = r#"
[shortcuts]
global_capture = "Cmd+DoubleClickLeft"
local_edit_pin = "MouseMiddle"
local_ocr = "DoubleClickRight"
"#;
        let mut parsed: AppConfig = toml::from_str(edited).expect("parse edited config");
        parsed.sanitize();
        let defaults = ShortcutConfig::default();
        assert_eq!(parsed.shortcuts.global_capture, defaults.global_capture);
        assert_eq!(parsed.shortcuts.local_edit_pin, defaults.local_edit_pin);
        assert_eq!(
            parsed.shortcuts.local_ocr,
            "DoubleClickRight".parse::<HotkeyBinding>().unwrap()
        );
    }

    #[test]
    fn jpeg_quality_sanitizes_to_1_through_100() {
        let mut low: AppConfig = toml::from_str("jpeg_quality = 0").unwrap();
        low.sanitize();
        assert_eq!(low.jpeg_quality, 1);

        let mut high: AppConfig = toml::from_str("jpeg_quality = 250").unwrap();
        high.sanitize();
        assert_eq!(high.jpeg_quality, 100);
    }

    #[test]
    fn scroll_capture_quality_roundtrips_defaults_and_resets_with_capture_page() {
        for raw in ["", "scroll_capture_quality = 'future'"] {
            let mut cfg: AppConfig = toml::from_str(raw).unwrap();
            cfg.sanitize();
            assert_eq!(cfg.scroll_capture_quality, ScrollCaptureQuality::Original);
        }
        for quality in ScrollCaptureQuality::ALL {
            let cfg = AppConfig {
                scroll_capture_quality: quality,
                ..Default::default()
            };
            let parsed: AppConfig = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
            assert_eq!(parsed.scroll_capture_quality, quality);
        }
        let mut cfg = AppConfig {
            scroll_capture_quality: ScrollCaptureQuality::Compact,
            ..Default::default()
        };
        let saved = cfg.clone();
        cfg.reset_page(SettingsCategory::General);
        assert_eq!(cfg.scroll_capture_quality, ScrollCaptureQuality::Compact);
        cfg.reset_page(SettingsCategory::Capture);
        assert_eq!(cfg.scroll_capture_quality, ScrollCaptureQuality::Original);
        cfg.restore_page(SettingsCategory::Capture, saved);
        assert_eq!(cfg.scroll_capture_quality, ScrollCaptureQuality::Compact);
    }

    #[test]
    fn auto_save_config_defaults_migration_roundtrip_and_reset_undo() {
        // Legacy config without [auto_save] populates safe defaults.
        let mut legacy: AppConfig = toml::from_str("language = \"en\"\n").unwrap();
        legacy.sanitize();
        assert!(!legacy.auto_save.enabled);
        assert_eq!(legacy.auto_save.directory, default_auto_save_dir());
        assert_eq!(legacy.auto_save.retention, AutoSaveRetention::SevenDays);
        assert_eq!(legacy.auto_save.cleanup_mode, AutoSaveCleanupMode::Auto);

        // Unknown future enum variants and empty directory sanitize safely.
        let future = r#"
[auto_save]
enabled = true
directory = ""
retention = "ten-years"
cleanup_mode = "ai-magic"
"#;
        let mut parsed: AppConfig = toml::from_str(future).unwrap();
        parsed.sanitize();
        assert!(parsed.auto_save.enabled);
        assert_eq!(parsed.auto_save.directory, default_auto_save_dir());
        assert_eq!(parsed.auto_save.retention, AutoSaveRetention::SevenDays);
        assert_eq!(parsed.auto_save.cleanup_mode, AutoSaveCleanupMode::Auto);

        // Full roundtrip with custom settings.
        let mut custom = AppConfig::default();
        custom.auto_save.enabled = true;
        custom.auto_save.directory = PathBuf::from("/tmp/schim-custom-autosave");
        custom.auto_save.retention = AutoSaveRetention::ThirtyDays;
        custom.auto_save.cleanup_mode = AutoSaveCleanupMode::ManualOnly;
        let toml_str = toml::to_string_pretty(&custom).unwrap();
        let reloaded: AppConfig = toml::from_str(&toml_str).unwrap();
        assert_eq!(reloaded.auto_save, custom.auto_save);

        // Reset Capture page resets auto_save; other pages leave it untouched; Undo restores it.
        let before = custom.clone();
        let mut other_page = custom.clone();
        other_page.reset_page(SettingsCategory::Recording);
        assert_eq!(other_page.auto_save, custom.auto_save);

        custom.reset_page(SettingsCategory::Capture);
        assert_eq!(custom.auto_save, AutoSaveConfig::default());
        custom.restore_page(SettingsCategory::Capture, before.clone());
        assert_eq!(custom.auto_save, before.auto_save);
    }
}
