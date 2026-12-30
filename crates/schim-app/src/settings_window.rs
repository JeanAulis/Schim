//! Native settings window controller, intents and physical key recording.

mod feedback;
mod navigation;
use schim_render::settings_view::Destination;
mod services;
use services::Editor;
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use schim_core::i18n;
use schim_core::{
    AutoSaveCleanupMode, AutoSaveCleanupScope, AutoSaveDirSummary, AutoSaveEntry,
    AutoSaveRetention, COLOR_FORMAT_PRESETS, COLOR_PRESETS, ClickButton, ClickTracker,
    ComponentStateView, DOUBLE_CLICK_SLOP, GIF_FPS_PRESETS, GpuPowerPreference, HotkeyBinding,
    JPEG_QUALITY_PRESETS, LOG_MAX_KB_PRESETS, Language, LogEntry, LogLevel, MP4_FPS_PRESETS,
    MouseGesture, OcrAccuracy, PointF, RecordingFormatPref, STROKE_WIDTH_PRESETS, ScreenshotFormat,
    ScrollCaptureQuality, ScrollCaptureRateMode, ScrollCaptureSpeed, SettingsCategory, ShortcutKey,
    ShortcutModifiers, ShortcutSlot, ThemeMode, UpdateCheckFrequency, UpdateStatus,
    find_cleanup_candidates, format_bytes, summarize_auto_save_dir,
};
use schim_pal::paths::pretty_display_path;
use schim_pal::platform::{double_click_interval, focus_regular_window};
use schim_render::{
    DirectoryTarget, DropdownId, GpuContext, SETTINGS_WINDOW_HEIGHT, SETTINGS_WINDOW_MIN_HEIGHT,
    SETTINGS_WINDOW_MIN_WIDTH, SETTINGS_WINDOW_WIDTH, Scene, SettingsButtonKind, SettingsLayout,
    SettingsPanelView, SettingsValuesView, TextEngine, WindowSurface, settings_window_bg,
};
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Theme, Window};

use crate::config::{AppConfig, BootSnapshot, ConfigChange};
use crate::logging;

/// Maps physical ANSI keys (ignoring macOS `Option` dead-key layout transforms) to `ShortcutKey`.
pub fn physical_key_to_shortcut_key(code: KeyCode) -> Option<ShortcutKey> {
    let ch = match code {
        KeyCode::KeyA => 'A',
        KeyCode::KeyB => 'B',
        KeyCode::KeyC => 'C',
        KeyCode::KeyD => 'D',
        KeyCode::KeyE => 'E',
        KeyCode::KeyF => 'F',
        KeyCode::KeyG => 'G',
        KeyCode::KeyH => 'H',
        KeyCode::KeyI => 'I',
        KeyCode::KeyJ => 'J',
        KeyCode::KeyK => 'K',
        KeyCode::KeyL => 'L',
        KeyCode::KeyM => 'M',
        KeyCode::KeyN => 'N',
        KeyCode::KeyO => 'O',
        KeyCode::KeyP => 'P',
        KeyCode::KeyQ => 'Q',
        KeyCode::KeyR => 'R',
        KeyCode::KeyS => 'S',
        KeyCode::KeyT => 'T',
        KeyCode::KeyU => 'U',
        KeyCode::KeyV => 'V',
        KeyCode::KeyW => 'W',
        KeyCode::KeyX => 'X',
        KeyCode::KeyY => 'Y',
        KeyCode::KeyZ => 'Z',
        KeyCode::Digit0 => '0',
        KeyCode::Digit1 => '1',
        KeyCode::Digit2 => '2',
        KeyCode::Digit3 => '3',
        KeyCode::Digit4 => '4',
        KeyCode::Digit5 => '5',
        KeyCode::Digit6 => '6',
        KeyCode::Digit7 => '7',
        KeyCode::Digit8 => '8',
        KeyCode::Digit9 => '9',
        KeyCode::Minus => '-',
        KeyCode::Equal => '=',
        KeyCode::BracketLeft => '[',
        KeyCode::BracketRight => ']',
        KeyCode::Backslash => '\\',
        KeyCode::Semicolon => ';',
        KeyCode::Quote => '\'',
        KeyCode::Comma => ',',
        KeyCode::Period => '.',
        KeyCode::Slash => '/',
        KeyCode::Backquote => '`',
        KeyCode::Space => return Some(ShortcutKey::Space),
        KeyCode::Tab => return Some(ShortcutKey::Tab),
        KeyCode::Enter | KeyCode::NumpadEnter => return Some(ShortcutKey::Enter),
        KeyCode::Escape => return Some(ShortcutKey::Escape),
        KeyCode::F1 => return Some(ShortcutKey::F(1)),
        KeyCode::F2 => return Some(ShortcutKey::F(2)),
        KeyCode::F3 => return Some(ShortcutKey::F(3)),
        KeyCode::F4 => return Some(ShortcutKey::F(4)),
        KeyCode::F5 => return Some(ShortcutKey::F(5)),
        KeyCode::F6 => return Some(ShortcutKey::F(6)),
        KeyCode::F7 => return Some(ShortcutKey::F(7)),
        KeyCode::F8 => return Some(ShortcutKey::F(8)),
        KeyCode::F9 => return Some(ShortcutKey::F(9)),
        KeyCode::F10 => return Some(ShortcutKey::F(10)),
        KeyCode::F11 => return Some(ShortcutKey::F(11)),
        KeyCode::F12 => return Some(ShortcutKey::F(12)),
        _ => return None,
    };
    Some(ShortcutKey::Char(ch))
}

/// Converts `winit` modifier state into shortcut modifiers.
pub fn shortcut_modifiers(mods: ModifiersState) -> ShortcutModifiers {
    ShortcutModifiers {
        cmd: mods.super_key(),
        ctrl: mods.control_key(),
        alt: mods.alt_key(),
        shift: mods.shift_key(),
    }
}

/// Converts a `winit` physical key + modifier state into a `HotkeyBinding`.
pub fn key_event_to_binding(
    physical_key: PhysicalKey,
    mods: ModifiersState,
) -> Option<HotkeyBinding> {
    let PhysicalKey::Code(code) = physical_key else {
        return None;
    };
    let key = physical_key_to_shortcut_key(code)?;
    Some(HotkeyBinding::new(shortcut_modifiers(mods), key))
}

#[allow(clippy::large_enum_variant)] // short-lived return value; boxing buys nothing
pub enum SettingsOutcome {
    None,
    Redraw,
    ConfigUpdated(AppConfig, ConfigChange),
    ChooseDirectoryRequested(DirectoryTarget),
    OpenDirectoryRequested(DirectoryTarget),
    OpenLogFileRequested,
    CopyLogsRequested,
    UndoRequested,
    BackupRequested,
    ClearLogsRequested,
    CleanAutoSavesRequested(AutoSaveCleanupScope, Option<AppConfig>),
    ReloadRequested,
    OpenConfigRequested,
    CheckForUpdatesRequested,
    InstallUpdateRequested,
    CancelUpdateRequested,
    OpenFeedbackRequested,
    OpenReleasePageRequested,
    OpenWhatsNewRequested,
    InstallComponentRequested(usize),
    CancelComponentRequested(usize),
    QuitAppRequested,
    RestartAppRequested,
    CloseWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingAutoSaveCleanup {
    scope: AutoSaveCleanupScope,
    /// Present when this modal was triggered by shortening `auto_save.retention`:
    /// `(previous_retention, new_retention)`. Applied only on Confirm; reverted on Cancel.
    shorten_retention: Option<(AutoSaveRetention, AutoSaveRetention)>,
}

/// Interactive GPU-rendered Settings window with sidebar navigation, dropdowns, and live log viewer.
pub struct SettingsWindow {
    feedback: feedback::State,
    navigation: navigation::Navigation,
    ime_allowed: bool,
    backdrop: Option<schim_render::BaseLayer>,
    proxy: Editor,
    translation: Editor,
    pub window: Arc<Window>,
    win_surface: WindowSurface<'static>,
    scale_factor: f32,
    config: AppConfig,
    boot: BootSnapshot,
    app_version: String,
    update_status: UpdateStatus,
    active_category: SettingsCategory,
    open_dropdown: Option<DropdownId>,
    pending_middle: Option<(Instant, ShortcutSlot, HotkeyBinding)>,
    recording_slot: Option<ShortcutSlot>,
    recording_gesture: Option<HotkeyBinding>,
    /// Recognises the double clicks recorded as mouse-gesture shortcuts.
    clicks: ClickTracker,
    hovered_button: Option<SettingsButtonKind>,
    os_conflict_slots: Vec<ShortcutSlot>,
    body_scroll_y: f32,
    log_scroll_y: f32,
    cached_logs: Vec<LogEntry>,
    cached_log_gen: u64,
    log_bytes: u64,
    auto_save_summary: Option<AutoSaveDirSummary>,
    pending_confirmation: Option<SettingsButtonKind>,
    pending_confirmation_detail: Option<String>,
    pending_auto_save_cleanup: Option<PendingAutoSaveCleanup>,
    saved_until: Option<Instant>,
    status_message: String,
    status_is_error: bool,
    cursor_logical: PointF,
    modifiers: ModifiersState,
    layout: SettingsLayout,
    scene: Scene,
}

fn winit_theme(mode: ThemeMode) -> Option<Theme> {
    match mode {
        ThemeMode::System => None,
        ThemeMode::Light => Some(Theme::Light),
        ThemeMode::Dark => Some(Theme::Dark),
    }
}

impl SettingsWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        event_loop: &ActiveEventLoop,
        gpu: &GpuContext,
        config: AppConfig,
        boot: BootSnapshot,
        app_version: String,
        update_status: UpdateStatus,
        os_conflict_slots: Vec<ShortcutSlot>,
    ) -> Result<Self, String> {
        let attrs = Window::default_attributes()
            .with_title(i18n::t().settings_window_title)
            .with_theme(winit_theme(config.theme))
            .with_resizable(true)
            .with_visible(true)
            .with_inner_size(LogicalSize::new(
                f64::from(SETTINGS_WINDOW_WIDTH),
                f64::from(SETTINGS_WINDOW_HEIGHT),
            ))
            .with_min_inner_size(LogicalSize::new(
                f64::from(SETTINGS_WINDOW_MIN_WIDTH),
                f64::from(SETTINGS_WINDOW_MIN_HEIGHT),
            ));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("failed to create settings window: {e}"))?,
        );
        window.set_theme(winit_theme(config.theme));
        let _ = focus_regular_window(&*window);

        let scale_factor = window.scale_factor().max(1.0) as f32;
        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        let (status_message, status_is_error) = if config.storage_error {
            (i18n::t().storage_blocked.into(), true)
        } else if os_conflict_slots.is_empty() {
            (i18n::t().settings_status_ready.to_string(), false)
        } else {
            (i18n::t().settings_status_some_taken.to_string(), true)
        };

        window.request_redraw();

        let auto_save_summary = summarize_auto_save_dir(
            &config.auto_save.directory,
            config.auto_save.retention,
            SystemTime::now(),
        )
        .ok();

        Ok(Self {
            feedback: feedback::State::initial(config.storage_error),
            navigation: Default::default(),
            ime_allowed: false,
            backdrop: None,
            window,
            proxy: Editor::new(&config, true),
            win_surface,
            scale_factor,
            translation: Editor::new(&config, false),
            config,
            boot,
            app_version,
            update_status,
            active_category: SettingsCategory::General,
            open_dropdown: None,
            pending_middle: None,
            recording_slot: None,
            recording_gesture: None,
            clicks: ClickTracker::new(double_click_interval(), DOUBLE_CLICK_SLOP),
            hovered_button: None,
            os_conflict_slots,
            body_scroll_y: 0.0,
            log_scroll_y: 0.0,
            cached_logs: Vec::new(),
            cached_log_gen: 0,
            log_bytes: 0,
            auto_save_summary,
            pending_confirmation: None,
            pending_confirmation_detail: None,
            pending_auto_save_cleanup: None,
            saved_until: None,
            status_message,
            status_is_error,
            cursor_logical: PointF::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            layout: SettingsLayout::default(),
            scene: Scene::new(),
        })
    }

    pub fn focus(&self) {
        self.window.set_minimized(false);
        let _ = focus_regular_window(&*self.window);
        self.window.request_redraw();
    }

    pub fn select_updates(&mut self) {
        if self.pending_confirmation.is_some() || self.feedback.blocked() {
            return;
        }
        self.jump(Destination::Updates);
        self.window.request_redraw();
    }

    pub fn set_update_status(&mut self, status: UpdateStatus) {
        self.update_status = status;
        self.window.request_redraw();
    }

    pub fn refresh_logs_if_needed(&mut self) {
        if self.active_category == SettingsCategory::Capture {
            self.refresh_auto_save_summary();
            self.window.request_redraw();
        }
        if self.active_category == SettingsCategory::Logs {
            let log_gen = logging::generation();
            if log_gen != self.cached_log_gen {
                self.cached_logs = logging::snapshot_entries();
                self.cached_log_gen = log_gen;
                self.window.request_redraw();
            }
        }
    }

    pub fn refresh_usage(&mut self) {
        self.log_bytes = logging::disk_usage(&self.config.logging.directory);
        self.pending_confirmation = None;
        self.pending_confirmation_detail = None;
        self.pending_auto_save_cleanup = None;
    }

    pub fn refresh_auto_save_summary(&mut self) {
        self.auto_save_summary = summarize_auto_save_dir(
            &self.config.auto_save.directory,
            self.config.auto_save.retention,
            SystemTime::now(),
        )
        .ok();
    }

    pub fn current_logs(&self) -> &[LogEntry] {
        &self.cached_logs
    }

    pub fn show_save_result(&mut self, result: std::io::Result<()>) {
        if let Err(err) = result {
            self.set_status(i18n::fill(i18n::t().settings_save_failed, &[&err]), true);
            return;
        }
        if self.status_is_error {
            return;
        }
        let stamp = schim_pal::platform::local_timestamp_now();
        let time = stamp.rsplit(' ').next().unwrap_or(&stamp);
        self.status_message.push_str(" · ");
        self.status_message.push_str(time);
        self.status_is_error = false;
        self.saved_until = Some(Instant::now() + std::time::Duration::from_secs(5));
    }

    pub fn poll_middle(&mut self, now: Instant) -> (Option<Instant>, SettingsOutcome) {
        let Some((at, slot, binding)) = self.pending_middle else {
            return (None, SettingsOutcome::None);
        };
        if self.recording_slot != Some(slot) {
            self.pending_middle = None;
            return (None, SettingsOutcome::None);
        }
        if at > now {
            return (Some(at), SettingsOutcome::None);
        }
        self.pending_middle = None;
        self.clicks.reset();
        (None, self.commit_recorded_binding(slot, binding))
    }

    pub fn poll_saved_status(&mut self, now: Instant) -> Option<Instant> {
        if self.saved_until.is_some_and(|at| now >= at) {
            self.saved_until = None;
            self.window.request_redraw();
        }
        match (self.saved_until, self.feedback_wake(now)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub fn set_status(&mut self, msg: String, is_error: bool) {
        if is_error {
            self.note_error(&msg);
        } else if !self.feedback.blocked() {
            self.feedback.reset();
        }
        self.saved_until = None;
        self.status_message = msg;
        self.status_is_error = is_error;
        self.window.request_redraw();
    }

    /// Shows a green saved confirmation in the Settings footer for 5 seconds.
    pub fn set_saved_status(&mut self, msg: String) {
        if !self.feedback.blocked() {
            self.feedback.reset();
        }
        self.status_message = msg;
        self.status_is_error = false;
        self.saved_until = Some(Instant::now() + std::time::Duration::from_secs(5));
        self.window.request_redraw();
    }

    pub fn sync_from_app(
        &mut self,
        config: AppConfig,
        os_conflict_slots: Vec<ShortcutSlot>,
        status_message: String,
        status_is_error: bool,
    ) {
        self.pending_confirmation = None;
        self.pending_confirmation_detail = None;
        self.pending_auto_save_cleanup = None;
        if self.config.network_proxy != config.network_proxy {
            self.proxy = Editor::new(&config, true);
        }
        if self.config.translation != config.translation
            || self.config.translation_services != config.translation_services
        {
            self.translation = Editor::new(&config, false);
        }
        self.config = config;
        if let Some(search) = &mut self.navigation.search {
            search.refresh(&self.config.shortcuts);
        }
        self.refresh_auto_save_summary();
        self.window.set_theme(winit_theme(self.config.theme));
        self.os_conflict_slots = os_conflict_slots;
        self.recording_slot = None;
        self.open_dropdown = None;
        self.saved_until = None;
        if status_is_error {
            self.note_error(&status_message);
        }
        self.status_message = status_message;
        self.status_is_error = status_is_error;
        if self.active_category == SettingsCategory::Logs {
            self.refresh_usage();
            self.cached_logs = logging::snapshot_entries();
            self.cached_log_gen = logging::generation();
        }
        self.window.request_redraw();
    }

    /// Re-applies the window title after a UI language change.
    pub fn refresh_title(&self) {
        self.window.set_title(i18n::t().settings_window_title);
    }

    pub fn set_os_conflicts(&mut self, os_conflict_slots: Vec<ShortcutSlot>) {
        self.os_conflict_slots = os_conflict_slots;
        if !self.os_conflict_slots.is_empty() {
            self.saved_until = None;
            self.status_message = i18n::t().settings_status_register_failed.to_string();
            self.status_is_error = true;
        }
        self.window.request_redraw();
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        self.scale_factor = self.window.scale_factor().max(1.0) as f32;
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
    }

    pub fn set_modifiers(&mut self, mods: ModifiersState) {
        if self.modifiers != mods {
            self.clicks.reset();
            self.modifiers = mods;
        }
    }

    pub fn cancel_recording(&mut self) -> SettingsOutcome {
        self.clicks.reset();
        self.pending_middle = None;
        self.recording_gesture = None;
        if self.recording_slot.take().is_none() {
            return SettingsOutcome::None;
        }
        self.saved_until = None;
        self.status_message = i18n::t().settings_status_cancelled.to_string();
        self.status_is_error = false;
        SettingsOutcome::Redraw
    }

    pub fn on_theme_changed(&mut self, _theme: Theme) -> SettingsOutcome {
        SettingsOutcome::Redraw
    }

    fn is_dark(&self) -> bool {
        match self.config.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => !matches!(self.window.theme(), Some(Theme::Light)),
        }
    }

    pub fn render(
        &mut self,
        gpu: &GpuContext,
        text_engine: &mut TextEngine,
        filters: Option<&schim_render::FilterPipelineCache>,
        undo: Option<(Option<SettingsCategory>, bool)>,
        update_notes_range: Option<(&str, &str)>,
        optional_components: &[ComponentStateView<'_>],
    ) {
        if self.active_category == SettingsCategory::Logs {
            let log_gen = logging::generation();
            if log_gen != self.cached_log_gen {
                self.cached_logs = logging::snapshot_entries();
                self.cached_log_gen = log_gen;
            }
        }

        let phys = self.window.inner_size();
        let s = self.scale_factor.max(0.1);
        let vw = (phys.width as f32 / s).max(SETTINGS_WINDOW_MIN_WIDTH);
        let vh = (phys.height as f32 / s).max(SETTINGS_WINDOW_MIN_HEIGHT);
        let dark = self.is_dark();

        let save_dir_display = pretty_display_path(&self.config.save_directory);
        let auto_save_dir_display = pretty_display_path(&self.config.auto_save.directory);
        let recording_dir_display = pretty_display_path(&self.config.recording_directory);
        let log_dir_display = pretty_display_path(&self.config.logging.directory);

        if !self.feedback.blocked() {
            self.poll_editor();
            self.navigation.poll_paste(&self.config.shortcuts);
        }
        if self.feedback.blocked() {
            self.close_search();
        }
        let mut service = match self.active_category {
            SettingsCategory::Proxy => self.proxy.view(),
            SettingsCategory::Translation => {
                if !self.feedback.blocked()
                    && self.navigation.search.is_none()
                    && self.pending_confirmation.is_none()
                    && self.open_dropdown.is_none()
                    && self.translation.show_models()
                {
                    self.navigation.locate(Destination::Preference(
                        SettingsCategory::Translation,
                        DropdownId::TranslationModel,
                    ));
                    self.open_dropdown = Some(DropdownId::TranslationModel);
                }
                self.translation.view()
            }
            _ => Default::default(),
        };
        service.global_mode = self.config.network_proxy.mode;
        service.proxy_dirty = self.proxy.dirty;
        service.translation_dirty = self.translation.dirty;
        if self.active_category == SettingsCategory::Translation {
            service.services = self
                .config
                .services()
                .map(|c| schim_render::settings_view::ServiceSummary {
                    id: c.id,
                    name: &c.name,
                    model: &c.model,
                    target: c.target,
                    engine: c.engine,
                    active: c.id == self.config.translation.id,
                    proxy: c.proxy.as_ref().map(|p| p.mode),
                    loopback: c.engine >= 2
                        && schim_pal::platform::network::loopback_endpoint(&c.url),
                })
                .collect();
            service.services.sort_by_key(|s| (!s.active, s.id));
        }
        let dirty = service.dirty;
        let feedback = service.result;
        let status = services::footer(self.active_category, &service, &self.status_message);
        let reveal = !self.feedback.blocked()
            && self.navigation.search.is_none()
            && self.pending_confirmation.is_none()
            && std::mem::take(&mut self.navigation.reveal);
        let mut view = SettingsPanelView {
            viewport_logical: (vw, vh),
            scale_factor: self.scale_factor,
            dark,
            active_category: self.active_category,
            values: SettingsValuesView {
                navigation: self.navigation.view(),
                feedback: self.feedback.view(Instant::now()),
                language: self.config.language,
                theme: self.config.theme,
                menu_bar_click: self.config.menu_bar_click,
                show_in_dock: self.config.show_in_dock,
                gpu_power_preference: self.config.gpu_power_preference,
                service,
                update_check_frequency: self.config.update_check_frequency,
                include_prereleases: self.config.include_prereleases,
                default_color: self.config.default_color,
                stroke_width: self.config.stroke_width,
                color_format: self.config.color_format,
                ocr_accuracy: self.config.ocr_accuracy,
                scroll_capture_rate_mode: self.config.scroll_capture_rate_mode,
                scroll_capture_speed: self.config.scroll_capture_speed,
                scroll_capture_quality: self.config.scroll_capture_quality,
                screenshot_format: self.config.screenshot_format,
                jpeg_quality: self.config.jpeg_quality,
                capture_delay: self.config.capture_delay,
                record_delay: self.config.record_delay,
                window_snap: self.config.window_snap,
                show_capture_cursor: self.config.show_capture_cursor,
                auto_save_enabled: self.config.auto_save.enabled,
                auto_save_dir_display: &auto_save_dir_display,
                auto_save_retention: self.config.auto_save.retention,
                auto_save_cleanup_mode: self.config.auto_save.cleanup_mode,
                auto_save_summary: self.auto_save_summary.clone(),
                save_dir_display: &save_dir_display,
                recording_dir_display: &recording_dir_display,
                default_recording_format: self.config.default_recording_format,
                preview_size: self
                    .window
                    .current_monitor()
                    .map(|m| {
                        let s = m.size();
                        (s.width, s.height)
                    })
                    .unwrap_or((1920, 1080)),
                mp4: self.config.mp4,
                mp4_fps: self.config.mp4_fps,
                gif_fps: self.config.gif_fps,
                capture_system_audio: self.config.capture_system_audio,
                capture_microphone: self.config.capture_microphone,
                copy_recording_to_clipboard: self.config.copy_recording_to_clipboard,
                shortcuts: &self.config.shortcuts,
                log_bytes: self.log_bytes,
                undo,
                pending_confirmation: self.pending_confirmation,
                pending_confirmation_detail: self.pending_confirmation_detail.as_deref(),
                retention_days: self.config.logging.retention_days,
                log_level: self.config.logging.level,
                log_file_enabled: self.config.logging.file_enabled,
                log_max_file_size_kb: self.config.logging.max_file_size_kb,
                log_dir_display: &log_dir_display,
            },
            app_version: &self.app_version,
            update_status: &self.update_status,
            update_notes_range,
            optional_components,
            restart_needed: self.config.needs_restart_since(&self.boot),
            dock_restart_pending: self.config.show_in_dock != self.boot.show_in_dock,
            gpu_restart_pending: self.config.gpu_power_preference != self.boot.gpu_power_preference,
            open_dropdown: self.open_dropdown,
            recording_slot: self.recording_slot,
            hovered_button: self.hovered_button,
            os_conflict_slots: &self.os_conflict_slots,
            logs: &self.cached_logs,
            body_scroll_y: self.body_scroll_y,
            log_scroll_y: self.log_scroll_y,
            status_message: status,
            status_saved: !dirty
                && (self.saved_until.is_some() || matches!(feedback, Some((_, false)))),
            status_is_error: matches!(feedback, Some((_, true)))
                || (feedback.is_none() && !dirty && self.status_is_error),
        };
        let mut draw = |v: &SettingsPanelView<'_>| {
            schim_render::settings_view::draw_settings_with_feedback(
                &mut self.scene,
                v,
                text_engine,
                filters,
                &mut self.backdrop,
            )
        };
        self.layout = draw(&view);
        let (focus, scroll) = if reveal {
            navigation::Navigation::reveal_result(
                self.navigation.target,
                &self.layout,
                self.body_scroll_y,
            )
        } else {
            (self.navigation.focus, self.body_scroll_y)
        };
        self.body_scroll_y = scroll.clamp(0., self.layout.body_max_scroll);
        self.log_scroll_y = self.log_scroll_y.clamp(0., self.layout.log_max_scroll);
        // Present the located row and its recomputed hit rectangles together.
        // There is still a single submission, including on the first search jump.
        if (view.body_scroll_y - self.body_scroll_y).abs() > 0.1
            || (view.log_scroll_y - self.log_scroll_y).abs() > 0.1
            || focus != view.values.navigation.focus
        {
            view.values.navigation.focus = focus;
            view.body_scroll_y = self.body_scroll_y;
            view.log_scroll_y = self.log_scroll_y;
            self.layout = draw(&view);
        }
        self.navigation.focus = focus;
        let ime_allowed = self.layout.ime_caret.is_some()
            && !self.feedback.blocked()
            && self.pending_confirmation.is_none()
            && self.open_dropdown.is_none();
        if self.ime_allowed != ime_allowed {
            self.ime_allowed = ime_allowed;
            self.window.set_ime_allowed(ime_allowed);
        }
        if ime_allowed && let Some(caret) = self.layout.ime_caret {
            self.window.set_ime_cursor_area(
                winit::dpi::LogicalPosition::new(caret.x, caret.y),
                LogicalSize::new(caret.width, caret.height),
            );
        }

        if let Err(e) = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            if self.backdrop.is_some() {
                schim_render::peniko::Color::TRANSPARENT
            } else {
                settings_window_bg(dark)
            },
            self.backdrop
                .as_ref()
                .map(schim_render::BaseLayer::full_draw),
        ) {
            tracing::error!(error = %e, "settings window render failed");
        }
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> SettingsOutcome {
        let s = f64::from(self.scale_factor.max(0.1));
        let pt = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
        self.cursor_logical = pt;
        let hovered = self.layout.hit_test(pt);
        if hovered != self.hovered_button {
            use winit::window::CursorIcon;
            self.window.set_cursor(match hovered {
                Some(SettingsButtonKind::EditField(_) | SettingsButtonKind::SearchInput) => {
                    CursorIcon::Text
                }
                Some(SettingsButtonKind::ModalPanel) => CursorIcon::Default,
                Some(_) => CursorIcon::Pointer,
                None => CursorIcon::Default,
            });
            self.hovered_button = hovered;
            SettingsOutcome::Redraw
        } else {
            SettingsOutcome::None
        }
    }

    pub fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) -> SettingsOutcome {
        if self.pending_confirmation.is_some() || self.feedback.blocked() {
            return SettingsOutcome::None;
        }
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, y) => -y * 28.0,
            MouseScrollDelta::PixelDelta(pos) => -(pos.y as f32) / self.scale_factor.max(0.1),
        };
        if dy.abs() < 0.01 {
            return SettingsOutcome::None;
        }

        if self.navigation.scroll_search(dy) {
            return SettingsOutcome::Redraw;
        }
        let mut changed = self.open_dropdown.take().is_some();
        changed |= self.navigation.target.take().is_some();
        changed |= self.navigation.focus.take().is_some();
        if self
            .layout
            .log_box_rect
            .is_some_and(|r| r.contains(self.cursor_logical))
            && self.layout.log_max_scroll > 0.5
        {
            let next = (self.log_scroll_y + dy).clamp(0.0, self.layout.log_max_scroll);
            if (next - self.log_scroll_y).abs() > 0.1 {
                self.log_scroll_y = next;
                return SettingsOutcome::Redraw;
            }
        }
        // Let the outer list take over when the log viewport reaches an edge.
        if self.layout.body_max_scroll > 0.5 {
            let next = (self.body_scroll_y + dy).clamp(0.0, self.layout.body_max_scroll);
            if (next - self.body_scroll_y).abs() > 0.1 {
                self.body_scroll_y = next;
                changed = true;
            }
        }

        if changed {
            SettingsOutcome::Redraw
        } else {
            SettingsOutcome::None
        }
    }

    pub fn on_mouse_input(&mut self, state: ElementState, button: MouseButton) -> SettingsOutcome {
        if self.feedback.blocked() {
            return match (state, button, self.layout.hit_test(self.cursor_logical)) {
                (
                    ElementState::Pressed,
                    MouseButton::Left,
                    Some(SettingsButtonKind::DialogAction(index)),
                ) => self.answer_dialog(index),
                _ => SettingsOutcome::None,
            };
        }
        if state == ElementState::Released {
            self.clicks.release(self.cursor_logical);
        }
        if state == ElementState::Pressed && button != MouseButton::Middle {
            self.pending_middle = None;
        }

        if state == ElementState::Pressed
            && let Some(slot) = self.recording_slot
            && let Some(outcome) = self.record_mouse_press(slot, button)
        {
            return outcome;
        }
        if button != MouseButton::Left || state != ElementState::Pressed {
            return SettingsOutcome::None;
        }

        let hit = self.layout.hit_test(self.cursor_logical);
        if self.pending_confirmation.is_some() {
            match hit {
                Some(SettingsButtonKind::ConfirmModal) => {}
                Some(SettingsButtonKind::ModalPanel) => return SettingsOutcome::None,
                _ => {
                    self.dismiss_confirmation();
                    return SettingsOutcome::Redraw;
                }
            }
        }

        if self.navigation.search.is_some() {
            return self.search_click(hit);
        }
        if hit != Some(SettingsButtonKind::FindSettings) {
            self.navigation.focus = None;
            self.navigation.target = None;
        }

        // Dismiss open dropdown if clicking outside it unless clicking an option or its trigger.
        if let Some(open_id) = self.open_dropdown {
            match hit {
                Some(SettingsButtonKind::DropdownOption(dd_id, idx)) if dd_id == open_id => {
                    self.open_dropdown = None;
                    return self.apply_dropdown_option(dd_id, idx);
                }
                Some(SettingsButtonKind::DropdownTrigger(dd_id)) if dd_id == open_id => {
                    self.open_dropdown = None;
                    return SettingsOutcome::Redraw;
                }
                Some(other @ SettingsButtonKind::DropdownTrigger(_)) => {
                    return self.invoke(other);
                }
                Some(
                    action @ (SettingsButtonKind::FindSettings | SettingsButtonKind::ShowUpdates),
                ) => {
                    self.open_dropdown = None;
                    return self.invoke(action);
                }
                Some(SettingsButtonKind::SidebarCategory(cat)) => {
                    self.open_dropdown = None;
                    self.switch_category(cat);
                    return SettingsOutcome::Redraw;
                }
                _ => {
                    self.open_dropdown = None;
                    return SettingsOutcome::Redraw;
                }
            }
        }

        self.poll_editor();
        if let Some(action) = hit
            && self.guard(action)
        {
            return SettingsOutcome::Redraw;
        }
        if !matches!(
            hit,
            Some(SettingsButtonKind::ClearCredential | SettingsButtonKind::ClearProxyCredential)
        ) && let Some(editor) = self.editor()
        {
            editor.focus(None);
        }
        let Some(btn) = hit else {
            if self.editor().is_some() {
                return SettingsOutcome::Redraw;
            }
            return self.cancel_recording();
        };

        self.invoke(btn)
    }

    fn invoke(&mut self, btn: SettingsButtonKind) -> SettingsOutcome {
        if self.navigation.search.is_some() {
            self.close_search();
        }
        if self.guard(btn) {
            return SettingsOutcome::Redraw;
        }
        self.feedback.begin(btn);
        match btn {
            SettingsButtonKind::DialogAction(_)
            | SettingsButtonKind::SearchInput
            | SettingsButtonKind::SearchItem(_) => SettingsOutcome::None,
            SettingsButtonKind::FindSettings => self.open_search(),
            SettingsButtonKind::ShowUpdates | SettingsButtonKind::OpenUpdates => {
                self.jump(Destination::Updates)
            }
            SettingsButtonKind::ShowFolders => self.jump(Destination::Folders),
            SettingsButtonKind::ViewServices => {
                self.jump(Destination::Page(SettingsCategory::Translation))
            }
            SettingsButtonKind::QuitApp => SettingsOutcome::QuitAppRequested,
            SettingsButtonKind::EditField(_)
            | SettingsButtonKind::RevertService
            | SettingsButtonKind::SaveService
            | SettingsButtonKind::TestService
            | SettingsButtonKind::ClearCredential
            | SettingsButtonKind::ClearProxyCredential
            | SettingsButtonKind::FetchModels => self.service_action(btn),
            SettingsButtonKind::AddService
            | SettingsButtonKind::EditService(_)
            | SettingsButtonKind::DeleteService(_)
            | SettingsButtonKind::ActivateService(_) => self.service_list_action(btn, false),
            SettingsButtonKind::SidebarCategory(cat) => {
                self.switch_category(cat);
                SettingsOutcome::Redraw
            }
            SettingsButtonKind::DropdownTrigger(dd_id) => {
                if dd_id == DropdownId::LogRequest {
                    self.navigation.requests.open(&self.cached_logs);
                }
                self.recording_slot = None;
                self.open_dropdown = Some(dd_id);
                SettingsOutcome::Redraw
            }
            SettingsButtonKind::DropdownOption(dd_id, idx) => {
                self.open_dropdown = None;
                self.apply_dropdown_option(dd_id, idx)
            }
            SettingsButtonKind::ChooseDirectory(target) => {
                self.recording_slot = None;
                SettingsOutcome::ChooseDirectoryRequested(target)
            }
            SettingsButtonKind::OpenDirectory(target) => {
                self.recording_slot = None;
                SettingsOutcome::OpenDirectoryRequested(target)
            }
            SettingsButtonKind::ClearPinMouse(slot, binding) => {
                self.cancel_recording();
                self.config.shortcuts.clear_pin_gesture(slot, binding);
                self.saved_until = None;
                self.status_message = i18n::fill(i18n::t().pin_mouse_removed, &[&slot.label()]);
                self.status_is_error = false;
                SettingsOutcome::ConfigUpdated(self.config.clone(), ConfigChange::Edit)
            }
            SettingsButtonKind::SlotPill(slot) | SettingsButtonKind::PinMouse(slot, _) => {
                if self.recording_slot == Some(slot) {
                    return self.cancel_recording();
                } else {
                    self.recording_gesture = match btn {
                        SettingsButtonKind::PinMouse(_, old) => old,
                        _ => self.config.shortcuts.pin_gestures(slot).first().copied(),
                    };
                    self.recording_slot = Some(slot);
                    self.clicks.reset();
                    let template = if slot.accepts_mouse() {
                        i18n::t().settings_status_recording_mouse
                    } else {
                        i18n::t().settings_status_recording
                    };
                    self.saved_until = None;
                    self.status_message = i18n::fill(template, &[&slot.label()]);
                    self.status_is_error = false;
                }
                SettingsOutcome::Redraw
            }
            SettingsButtonKind::ResetPageDefaults
            | SettingsButtonKind::ResetAllDefaults
            | SettingsButtonKind::ClearLogs => {
                self.recording_slot = None;
                self.pending_confirmation = Some(btn);
                self.pending_confirmation_detail = None;
                self.pending_auto_save_cleanup = None;
                SettingsOutcome::Redraw
            }
            SettingsButtonKind::CleanExpiredAutoSaves => {
                self.recording_slot = None;
                let retention = self.config.auto_save.retention.sanitized();
                if retention == AutoSaveRetention::Forever {
                    return SettingsOutcome::None;
                }
                self.prepare_manual_auto_save_cleanup(
                    SettingsButtonKind::CleanExpiredAutoSaves,
                    AutoSaveCleanupScope::Expired(retention),
                )
            }
            SettingsButtonKind::CleanAllAutoSaves => {
                self.recording_slot = None;
                self.prepare_manual_auto_save_cleanup(
                    SettingsButtonKind::CleanAllAutoSaves,
                    AutoSaveCleanupScope::All,
                )
            }
            SettingsButtonKind::ConfirmShortenAutoSaveRetention => SettingsOutcome::None,
            SettingsButtonKind::ModalPanel | SettingsButtonKind::CancelModal => {
                SettingsOutcome::None
            }
            SettingsButtonKind::ConfirmModal => {
                let Some(btn) = self.pending_confirmation.take() else {
                    return SettingsOutcome::None;
                };
                self.pending_confirmation_detail = None;
                let cleanup_plan = self.pending_auto_save_cleanup.take();
                if matches!(btn, SettingsButtonKind::DeleteService(_)) {
                    return self.service_list_action(btn, true);
                }
                if btn == SettingsButtonKind::ClearLogs {
                    self.navigation.requests = Default::default();
                    self.log_scroll_y = 0.;
                    return SettingsOutcome::ClearLogsRequested;
                }
                if matches!(
                    btn,
                    SettingsButtonKind::CleanExpiredAutoSaves
                        | SettingsButtonKind::CleanAllAutoSaves
                        | SettingsButtonKind::ConfirmShortenAutoSaveRetention
                ) {
                    return match cleanup_plan {
                        Some(plan) => {
                            let updated_cfg =
                                confirm_pending_auto_save_cleanup(&mut self.config, plan);
                            if updated_cfg.is_some() {
                                self.refresh_auto_save_summary();
                            }
                            SettingsOutcome::CleanAutoSavesRequested(plan.scope, updated_cfg)
                        }
                        None => SettingsOutcome::Redraw,
                    };
                }
                let change = if btn == SettingsButtonKind::ResetAllDefaults {
                    self.config = AppConfig {
                        last_update_check_epoch_secs: self.config.last_update_check_epoch_secs,
                        ..Default::default()
                    };
                    ConfigChange::ResetAll
                } else {
                    self.config.reset_page(self.active_category);
                    ConfigChange::ResetPage(self.active_category)
                };
                if matches!(
                    change,
                    ConfigChange::ResetAll | ConfigChange::ResetPage(SettingsCategory::Proxy)
                ) {
                    self.proxy = Editor::new(&self.config, true);
                }
                if matches!(
                    change,
                    ConfigChange::ResetAll | ConfigChange::ResetPage(SettingsCategory::Translation)
                ) {
                    self.translation = Editor::new(&self.config, false);
                }
                self.body_scroll_y = 0.;
                self.refresh_auto_save_summary();
                self.window.set_theme(winit_theme(self.config.theme));
                SettingsOutcome::ConfigUpdated(self.config.clone(), change)
            }
            SettingsButtonKind::UndoReset => SettingsOutcome::UndoRequested,
            SettingsButtonKind::BackupConfig => SettingsOutcome::BackupRequested,
            SettingsButtonKind::OpenConfigFile => {
                self.recording_slot = None;
                self.saved_until = None;
                self.status_message = i18n::t().settings_status_opened_config.to_string();
                self.status_is_error = false;
                SettingsOutcome::OpenConfigRequested
            }
            SettingsButtonKind::ReloadFromDisk => {
                self.recording_slot = None;
                SettingsOutcome::ReloadRequested
            }
            SettingsButtonKind::CheckForUpdates => {
                self.recording_slot = None;
                SettingsOutcome::CheckForUpdatesRequested
            }
            SettingsButtonKind::InstallUpdate => {
                self.recording_slot = None;
                SettingsOutcome::InstallUpdateRequested
            }
            SettingsButtonKind::CancelUpdate => {
                self.recording_slot = None;
                SettingsOutcome::CancelUpdateRequested
            }
            SettingsButtonKind::OpenFeedback => {
                self.recording_slot = None;
                SettingsOutcome::OpenFeedbackRequested
            }
            SettingsButtonKind::OpenReleasePage => {
                self.recording_slot = None;
                SettingsOutcome::OpenReleasePageRequested
            }
            SettingsButtonKind::OpenWhatsNew => {
                self.recording_slot = None;
                SettingsOutcome::OpenWhatsNewRequested
            }
            SettingsButtonKind::InstallComponent(idx) => {
                self.recording_slot = None;
                SettingsOutcome::InstallComponentRequested(idx)
            }
            SettingsButtonKind::CancelComponent(idx) => {
                self.recording_slot = None;
                SettingsOutcome::CancelComponentRequested(idx)
            }
            SettingsButtonKind::OpenLogFile => SettingsOutcome::OpenLogFileRequested,
            SettingsButtonKind::CopyLogs => SettingsOutcome::CopyLogsRequested,
            SettingsButtonKind::RefreshLogs => {
                self.refresh_usage();
                self.log_scroll_y = 0.;
                self.refresh_logs_if_needed();
                SettingsOutcome::Redraw
            }
            SettingsButtonKind::RestartApp => SettingsOutcome::RestartAppRequested,
            SettingsButtonKind::Close => SettingsOutcome::CloseWindow,
        }
    }

    pub fn on_key_input(&mut self, event: &KeyEvent) -> SettingsOutcome {
        if event.state != ElementState::Pressed {
            return SettingsOutcome::None;
        }

        if self.feedback.blocked() {
            return self.dialog_key(event);
        }
        match modal_key_action(self.pending_confirmation.is_some(), event.physical_key) {
            ModalKeyAction::Dismiss => {
                self.dismiss_confirmation();
                return SettingsOutcome::Redraw;
            }
            ModalKeyAction::Swallow => return SettingsOutcome::None,
            ModalKeyAction::PassThrough => {}
        }
        if let Some(outcome) = self.navigation_key(event) {
            return outcome;
        }
        if self.open_dropdown.is_none()
            && matches!(
                self.active_category,
                SettingsCategory::Translation | SettingsCategory::Proxy
            )
        {
            let mods = self.modifiers;
            let window = self.window.clone();
            if !event.repeat
                && (matches!(
                    event.physical_key,
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter)
                ) || (primary_modifier(mods)
                    && event.physical_key == PhysicalKey::Code(KeyCode::KeyS)))
            {
                return self.invoke(SettingsButtonKind::SaveService);
            }
            if self
                .editor()
                .unwrap()
                .key(&event.logical_key, mods, event.repeat, &window)
            {
                self.feedback.reset();
                if event.physical_key == PhysicalKey::Code(KeyCode::Tab)
                    && let Some(f) = self.editor().and_then(|editor| editor.focus)
                    && let Some((_, r, _)) = self
                        .layout
                        .field_positions
                        .iter()
                        .find(|(id, _, _)| *id == f)
                {
                    let body = self.layout.body_rect;
                    self.body_scroll_y = (self.body_scroll_y
                        + (r.y - body.y - 8.).min(0.)
                        + (r.bottom() - body.bottom() + 8.).max(0.))
                    .clamp(0., self.layout.body_max_scroll);
                }
                return SettingsOutcome::Redraw;
            }
        }
        if let Some(slot) = self.recording_slot {
            if matches!(event.physical_key, PhysicalKey::Code(KeyCode::Escape)) {
                return self.cancel_recording();
            }
            let Some(binding) = key_event_to_binding(event.physical_key, self.modifiers) else {
                return SettingsOutcome::None;
            };
            self.commit_recorded_binding(slot, binding)
        } else if self.open_dropdown.is_some()
            && matches!(event.physical_key, PhysicalKey::Code(KeyCode::Escape))
        {
            self.open_dropdown = None;
            SettingsOutcome::Redraw
        } else {
            match event.physical_key {
                PhysicalKey::Code(KeyCode::Escape) => self.request_close(),
                PhysicalKey::Code(KeyCode::KeyW) if primary_modifier(self.modifiers) => {
                    self.request_close()
                }
                PhysicalKey::Code(KeyCode::Digit1) if primary_modifier(self.modifiers) => {
                    self.switch_category(SettingsCategory::General);
                    SettingsOutcome::Redraw
                }
                PhysicalKey::Code(KeyCode::Digit2) if primary_modifier(self.modifiers) => {
                    self.switch_category(SettingsCategory::Capture);
                    SettingsOutcome::Redraw
                }
                PhysicalKey::Code(KeyCode::Digit3) if primary_modifier(self.modifiers) => {
                    self.switch_category(SettingsCategory::Recording);
                    SettingsOutcome::Redraw
                }
                PhysicalKey::Code(KeyCode::Digit4) if primary_modifier(self.modifiers) => {
                    self.switch_category(SettingsCategory::Shortcuts);
                    SettingsOutcome::Redraw
                }
                PhysicalKey::Code(KeyCode::Digit5) if primary_modifier(self.modifiers) => {
                    self.switch_category(SettingsCategory::Translation);
                    SettingsOutcome::Redraw
                }
                PhysicalKey::Code(KeyCode::Digit6) if primary_modifier(self.modifiers) => {
                    self.switch_category(SettingsCategory::Proxy);
                    SettingsOutcome::Redraw
                }
                PhysicalKey::Code(KeyCode::Digit7) if primary_modifier(self.modifiers) => {
                    self.switch_category(SettingsCategory::Logs);
                    SettingsOutcome::Redraw
                }
                _ => SettingsOutcome::None,
            }
        }
    }

    /// While recording `slot`, turns mouse presses into gesture bindings: a middle press
    /// anywhere, a right double-click anywhere, or a left double-click on the recording pill
    /// (left only for slots that accept gestures, so a single click elsewhere still cancels).
    /// `None` hands the press to the normal click handling.
    fn record_mouse_press(
        &mut self,
        slot: ShortcutSlot,
        button: MouseButton,
    ) -> Option<SettingsOutcome> {
        let pt = self.cursor_logical;
        let gesture = match button {
            MouseButton::Middle if slot.accepts_mouse() => {
                let now = Instant::now();
                if !self.clicks.press(ClickButton::Middle, now, pt) {
                    self.pending_middle = Some((
                        now + self.clicks.interval(),
                        slot,
                        HotkeyBinding::mouse(
                            shortcut_modifiers(self.modifiers),
                            MouseGesture::MiddleClick,
                        ),
                    ));
                    return Some(SettingsOutcome::None);
                }
                MouseGesture::DoubleMiddleClick
            }
            MouseButton::Middle => MouseGesture::MiddleClick,
            MouseButton::Right => {
                if !self.clicks.press(ClickButton::Right, Instant::now(), pt) {
                    return Some(SettingsOutcome::None);
                }
                MouseGesture::DoubleRightClick
            }
            MouseButton::Left
                if slot.accepts_mouse()
                    && self.layout.hit_test(pt) == Some(SettingsButtonKind::SlotPill(slot)) =>
            {
                if !self.clicks.press(ClickButton::Left, Instant::now(), pt) {
                    return Some(SettingsOutcome::None);
                }
                MouseGesture::DoubleLeftClick
            }
            _ => return None,
        };
        let binding = HotkeyBinding::mouse(shortcut_modifiers(self.modifiers), gesture);
        Some(self.commit_recorded_binding(slot, binding))
    }

    /// Validates and stores a recorded binding; on a conflict or rule violation the error is
    /// shown in the status bar and recording stays active.
    fn commit_recorded_binding(
        &mut self,
        slot: ShortcutSlot,
        binding: HotkeyBinding,
    ) -> SettingsOutcome {
        self.pending_middle = None;
        let pin_mouse = slot.is_pin_action() && binding.key.is_mouse();
        let result = if pin_mouse {
            self.config
                .shortcuts
                .set_pin_gesture(slot, self.recording_gesture, binding)
        } else {
            self.config.shortcuts.try_set(slot, binding)
        };
        match result {
            Ok(()) => {
                self.recording_slot = None;
                self.saved_until = None;
                self.status_message = i18n::fill(
                    i18n::t().settings_status_updated,
                    &[&slot.label(), &binding.display_platform()],
                );
                self.status_is_error = false;
                SettingsOutcome::ConfigUpdated(self.config.clone(), ConfigChange::Edit)
            }
            Err(err) => {
                self.saved_until = None;
                self.status_message = match err {
                    schim_core::ShortcutError::Conflict { existing } if pin_mouse => {
                        i18n::fill(i18n::t().pin_mouse_conflict, &[&existing.label()])
                    }
                    _ => err.to_string(),
                };
                self.status_is_error = true;
                SettingsOutcome::Redraw
            }
        }
    }

    fn switch_category(&mut self, cat: SettingsCategory) {
        self.close_search();
        let from_updates = self.navigation.updates;
        self.navigation = Default::default();
        self.hovered_button = None;
        self.pending_confirmation = None;
        self.pending_confirmation_detail = None;
        self.pending_auto_save_cleanup = None;
        if self.active_category != cat || from_updates {
            tracing::debug!(?cat, "settings page selected");
            self.feedback.reset();
            if let Some(editor) = self.editor() {
                editor.focus(None)
            }
            if !self.status_is_error {
                self.saved_until = None;
                self.status_message = i18n::t().settings_status_ready.into();
            }
            self.active_category = cat;
            self.body_scroll_y = 0.0;
            self.log_scroll_y = 0.0;
        }
        self.recording_slot = None;
        self.recording_gesture = None;
        self.pending_middle = None;
        self.open_dropdown = None;
        if cat == SettingsCategory::Capture {
            self.refresh_auto_save_summary();
        }
        if cat == SettingsCategory::Logs {
            self.refresh_usage();
            self.cached_logs = logging::snapshot_entries();
            self.cached_log_gen = logging::generation();
        }
    }

    fn dismiss_confirmation(&mut self) {
        self.pending_confirmation = None;
        self.pending_confirmation_detail = None;
        if let Some(plan) = self.pending_auto_save_cleanup.take()
            && let Some(msg) = cancel_pending_auto_save_cleanup(&mut self.config, plan)
        {
            self.saved_until = None;
            self.status_message = msg;
            self.status_is_error = false;
            self.refresh_auto_save_summary();
        }
    }

    fn prepare_manual_auto_save_cleanup(
        &mut self,
        button: SettingsButtonKind,
        scope: AutoSaveCleanupScope,
    ) -> SettingsOutcome {
        let t = i18n::t();
        match find_cleanup_candidates(&self.config.auto_save.directory, scope, SystemTime::now()) {
            Ok(candidates) if candidates.is_empty() => {
                self.refresh_auto_save_summary();
                let msg = match scope {
                    AutoSaveCleanupScope::Expired(_) => t.auto_save_status_no_expired,
                    AutoSaveCleanupScope::All => t.auto_save_status_no_files,
                };
                self.set_status(msg.to_string(), false);
                SettingsOutcome::Redraw
            }
            Ok(candidates) => {
                let total_bytes: u64 = candidates
                    .iter()
                    .fold(0u64, |acc, e| acc.saturating_add(e.size_bytes));
                let size_str = format_bytes(total_bytes);
                let file_list = format_candidate_preview(&candidates);
                let detail = match scope {
                    AutoSaveCleanupScope::Expired(ret) => i18n::fill(
                        t.auto_save_confirm_expired_detail,
                        &[
                            &candidates.len(),
                            &retention_display_label(ret),
                            &size_str,
                            &file_list,
                        ],
                    ),
                    AutoSaveCleanupScope::All => i18n::fill(
                        t.auto_save_confirm_all_detail,
                        &[&candidates.len(), &size_str, &file_list],
                    ),
                };
                self.pending_confirmation = Some(button);
                self.pending_confirmation_detail = Some(detail);
                self.pending_auto_save_cleanup = Some(PendingAutoSaveCleanup {
                    scope,
                    shorten_retention: None,
                });
                SettingsOutcome::Redraw
            }
            Err(err) => {
                self.auto_save_summary = None;
                self.set_status(i18n::fill(t.auto_save_status_scan_failed, &[&err]), true);
                SettingsOutcome::Redraw
            }
        }
    }

    fn apply_dropdown_option(&mut self, dd_id: DropdownId, idx: usize) -> SettingsOutcome {
        let mut changed = true;
        let mut restart_item = false;

        match dd_id {
            DropdownId::Language => {
                if let Some(&lang) = Language::ALL.get(idx) {
                    self.config.language = lang;
                } else {
                    changed = false;
                }
            }
            DropdownId::Appearance => {
                if let Some(&mode) = ThemeMode::ALL.get(idx) {
                    self.config.theme = mode;
                    self.window.set_theme(winit_theme(mode));
                } else {
                    changed = false;
                }
            }
            DropdownId::MenuClick => {
                if let Some(&click) = schim_core::settings::MenuBarClick::ALL.get(idx) {
                    self.config.menu_bar_click = click;
                } else {
                    changed = false;
                }
            }
            DropdownId::DockVisibility => {
                if let Some(&show) = [false, true].get(idx) {
                    self.config.show_in_dock = show;
                    restart_item = true;
                } else {
                    changed = false;
                }
            }
            DropdownId::GpuPower => {
                if let Some(&pref) = GpuPowerPreference::ALL.get(idx) {
                    self.config.gpu_power_preference = pref;
                    restart_item = true;
                } else {
                    changed = false;
                }
            }
            DropdownId::NetworkProxy
            | DropdownId::ServiceProxy
            | DropdownId::TranslationModel
            | DropdownId::ProxyProtocol
            | DropdownId::TranslationEngine
            | DropdownId::TranslationTarget => {
                if let Some(editor) = self.editor() {
                    editor.choose(dd_id, idx)
                }
                if dd_id == DropdownId::NetworkProxy {
                    self.body_scroll_y = 0.;
                } else if dd_id == DropdownId::TranslationEngine {
                    self.navigation
                        .locate(Destination::Preference(self.active_category, dd_id));
                }
                return SettingsOutcome::Redraw;
            }
            DropdownId::AutoCheckUpdates => {
                if let Some(&freq) = UpdateCheckFrequency::ALL.get(idx) {
                    self.config.update_check_frequency = freq;
                    self.config.auto_check_updates = freq != UpdateCheckFrequency::Manual;
                } else {
                    changed = false;
                }
            }
            DropdownId::UpdateChannel => {
                if let Some(&pre) = [true, false].get(idx) {
                    self.config.include_prereleases = pre;
                } else {
                    changed = false;
                }
            }
            DropdownId::DefaultColor => {
                if let Some(&c) = COLOR_PRESETS.get(idx) {
                    self.config.default_color = c;
                } else {
                    changed = false;
                }
            }
            DropdownId::StrokeWidth => {
                if let Some(&w) = STROKE_WIDTH_PRESETS.get(idx) {
                    self.config.stroke_width = w;
                } else {
                    changed = false;
                }
            }
            DropdownId::ColorFormat => {
                if let Some(&fmt) = COLOR_FORMAT_PRESETS.get(idx) {
                    self.config.color_format = fmt;
                } else {
                    changed = false;
                }
            }
            DropdownId::OcrAccuracy => {
                if let Some(&acc) = OcrAccuracy::ALL.get(idx) {
                    self.config.ocr_accuracy = acc;
                } else {
                    changed = false;
                }
            }
            DropdownId::ScrollCaptureRateMode => {
                if let Some(&mode) = ScrollCaptureRateMode::ALL.get(idx) {
                    self.config.scroll_capture_rate_mode = mode;
                } else {
                    changed = false;
                }
            }
            DropdownId::ScrollCaptureSpeed => {
                if let Some(&speed) = ScrollCaptureSpeed::ALL.get(idx) {
                    self.config.scroll_capture_speed = speed;
                    self.config.scroll_capture_rate_mode = ScrollCaptureRateMode::Manual;
                } else {
                    changed = false;
                }
            }
            DropdownId::ScrollCaptureQuality => {
                if let Some(&quality) = ScrollCaptureQuality::ALL.get(idx) {
                    self.config.scroll_capture_quality = quality;
                } else {
                    changed = false;
                }
            }
            DropdownId::ScreenshotFormat => {
                if let Some(&fmt) = ScreenshotFormat::ALL.get(idx) {
                    self.config.screenshot_format = fmt;
                } else {
                    changed = false;
                }
            }
            DropdownId::JpegQuality => {
                if let Some(&q) = JPEG_QUALITY_PRESETS.get(idx) {
                    self.config.jpeg_quality = q;
                } else {
                    changed = false;
                }
            }
            DropdownId::CaptureDelay | DropdownId::RecordDelay => {
                if let Some(&value) = schim_core::settings::DELAYS.get(idx) {
                    if dd_id == DropdownId::CaptureDelay {
                        self.config.capture_delay = value;
                    } else {
                        self.config.record_delay = value;
                    }
                } else {
                    changed = false;
                }
            }
            DropdownId::WindowSnap => {
                if let Some(&val) = [true, false].get(idx) {
                    self.config.window_snap = val;
                } else {
                    changed = false;
                }
            }
            DropdownId::ShowCaptureCursor => {
                if let Some(&val) = [true, false].get(idx) {
                    self.config.show_capture_cursor = val;
                } else {
                    changed = false;
                }
            }
            DropdownId::AutoSaveEnabled => {
                if let Some(&enabled) = [true, false].get(idx) {
                    self.config.auto_save.enabled = enabled;
                } else {
                    changed = false;
                }
            }
            DropdownId::AutoSaveRetention => {
                if let Some(&new_ret) = AutoSaveRetention::ALL.get(idx) {
                    match select_auto_save_retention(&mut self.config, new_ret, SystemTime::now()) {
                        RetentionSelectionOutcome::Unchanged => {
                            changed = false;
                        }
                        RetentionSelectionOutcome::Applied => {
                            self.refresh_auto_save_summary();
                        }
                        RetentionSelectionOutcome::NeedsConfirmation { detail, plan } => {
                            self.pending_confirmation =
                                Some(SettingsButtonKind::ConfirmShortenAutoSaveRetention);
                            self.pending_confirmation_detail = Some(detail);
                            self.pending_auto_save_cleanup = Some(plan);
                            return SettingsOutcome::Redraw;
                        }
                        RetentionSelectionOutcome::ScanFailed(err) => {
                            self.auto_save_summary = None;
                            self.saved_until = None;
                            self.status_message =
                                i18n::fill(i18n::t().auto_save_status_scan_failed, &[&err]);
                            self.status_is_error = true;
                            return SettingsOutcome::Redraw;
                        }
                    }
                } else {
                    changed = false;
                }
            }
            DropdownId::AutoSaveCleanupMode => {
                if let Some(&mode) = AutoSaveCleanupMode::ALL.get(idx) {
                    self.config.auto_save.cleanup_mode = mode;
                } else {
                    changed = false;
                }
            }
            DropdownId::DefaultRecordingFormat => {
                if let Some(&fmt) = RecordingFormatPref::ALL.get(idx) {
                    self.config.default_recording_format = fmt;
                } else {
                    changed = false;
                }
            }
            DropdownId::Mp4Resolution => {
                if let Some(&value) = schim_core::recording::Resolution::ALL.get(idx) {
                    self.config.mp4.resolution = value;
                } else {
                    changed = false;
                }
            }
            DropdownId::Mp4Quality => {
                if let Some(&value) = schim_core::recording::Quality::ALL.get(idx) {
                    self.config.mp4.quality = value;
                } else {
                    changed = false;
                }
            }
            DropdownId::Mp4Codec => {
                if let Some(&value) = schim_core::recording::Codec::ALL.get(idx) {
                    self.config.mp4.codec = value;
                } else {
                    changed = false;
                }
            }
            DropdownId::Mp4Fps => {
                if let Some(&fps) = MP4_FPS_PRESETS.get(idx) {
                    self.config.mp4_fps = fps;
                } else {
                    changed = false;
                }
            }
            DropdownId::GifFps => {
                if let Some(&fps) = GIF_FPS_PRESETS.get(idx) {
                    self.config.gif_fps = fps;
                } else {
                    changed = false;
                }
            }
            DropdownId::SystemAudio => {
                if let Some(&val) = [true, false].get(idx) {
                    self.config.capture_system_audio = val;
                } else {
                    changed = false;
                }
            }
            DropdownId::Microphone => {
                if let Some(&val) = [true, false].get(idx) {
                    self.config.capture_microphone = val;
                } else {
                    changed = false;
                }
            }
            DropdownId::CopyRecordingToClipboard => {
                if let Some(&val) = [true, false].get(idx) {
                    self.config.copy_recording_to_clipboard = val;
                } else {
                    changed = false;
                }
            }
            DropdownId::LogRequest => {
                if self.navigation.requests.choose(idx) {
                    self.open_dropdown = Some(dd_id);
                } else {
                    self.log_scroll_y = 0.;
                }
                return SettingsOutcome::Redraw;
            }
            DropdownId::LogLevel => {
                if let Some(&lvl) = LogLevel::ALL.get(idx) {
                    self.config.logging.level = lvl;
                } else {
                    changed = false;
                }
            }
            DropdownId::LogToFile => {
                if let Some(&enabled) = [true, false].get(idx) {
                    self.config.logging.file_enabled = enabled;
                } else {
                    changed = false;
                }
            }
            DropdownId::LogRetention => {
                if let Some(&days) = schim_core::LOG_RETENTION_DAYS.get(idx) {
                    self.config.logging.retention_days = days;
                } else {
                    changed = false;
                }
            }
            DropdownId::LogMaxFileSize => {
                if let Some(&kb) = LOG_MAX_KB_PRESETS.get(idx) {
                    self.config.logging.max_file_size_kb = kb;
                } else {
                    changed = false;
                }
            }
        }

        if !changed {
            return SettingsOutcome::Redraw;
        }

        self.saved_until = None;
        self.status_message = if restart_item && self.config.needs_restart_since(&self.boot) {
            i18n::t().settings_status_pref_restart.to_string()
        } else {
            i18n::t().settings_status_pref_saved.to_string()
        };
        self.status_is_error = false;
        SettingsOutcome::ConfigUpdated(self.config.clone(), ConfigChange::Edit)
    }
}

enum RetentionSelectionOutcome {
    Unchanged,
    Applied,
    NeedsConfirmation {
        detail: String,
        plan: PendingAutoSaveCleanup,
    },
    ScanFailed(std::io::Error),
}

/// Evaluates selecting `new_ret` for `config.auto_save.retention`.
///
/// When shortening retention and expired auto-saved files exist, leaves `config` unchanged and
/// returns [`RetentionSelectionOutcome::NeedsConfirmation`] so cancelling restores the previous
/// setting without modifying config or deleting files.
fn select_auto_save_retention(
    config: &mut AppConfig,
    new_ret: AutoSaveRetention,
    now: SystemTime,
) -> RetentionSelectionOutcome {
    let old_ret = config.auto_save.retention.sanitized();
    let new_ret = new_ret.sanitized();
    if new_ret == old_ret {
        return RetentionSelectionOutcome::Unchanged;
    }
    if new_ret.is_shorter_than(old_ret) {
        let scope = AutoSaveCleanupScope::Expired(new_ret);
        match find_cleanup_candidates(&config.auto_save.directory, scope, now) {
            Ok(candidates) if !candidates.is_empty() => {
                let t = i18n::t();
                let total_bytes: u64 = candidates
                    .iter()
                    .fold(0u64, |acc, e| acc.saturating_add(e.size_bytes));
                let size_str = format_bytes(total_bytes);
                let file_list = format_candidate_preview(&candidates);
                let detail = i18n::fill(
                    t.auto_save_confirm_shorten_detail,
                    &[
                        &retention_display_label(new_ret),
                        &candidates.len(),
                        &size_str,
                        &file_list,
                    ],
                );
                return RetentionSelectionOutcome::NeedsConfirmation {
                    detail,
                    plan: PendingAutoSaveCleanup {
                        scope,
                        shorten_retention: Some((old_ret, new_ret)),
                    },
                };
            }
            Ok(_) => {}
            Err(err) => {
                // Never modify or persist a shorter retention when directory scanning fails;
                // otherwise a later auto-cleanup could delete files without user confirmation.
                return RetentionSelectionOutcome::ScanFailed(err);
            }
        }
    }
    config.auto_save.retention = new_ret;
    RetentionSelectionOutcome::Applied
}

/// Applies the pending shorter retention to `config` when the user confirms the red danger modal.
fn confirm_pending_auto_save_cleanup(
    config: &mut AppConfig,
    plan: PendingAutoSaveCleanup,
) -> Option<AppConfig> {
    let (_, new_ret) = plan.shorten_retention?;
    config.auto_save.retention = new_ret;
    Some(config.clone())
}

/// Restores the previous retention (leaving config unchanged) and returns the status notice
/// when the user cancels a retention-shortening confirmation modal.
fn cancel_pending_auto_save_cleanup(
    config: &mut AppConfig,
    plan: PendingAutoSaveCleanup,
) -> Option<String> {
    let (old_ret, _) = plan.shorten_retention?;
    config.auto_save.retention = old_ret;
    Some(i18n::fill(
        i18n::t().auto_save_status_kept_old,
        &[&retention_display_label(old_ret)],
    ))
}

fn retention_display_label(retention: AutoSaveRetention) -> &'static str {
    let t = i18n::t();
    match retention.sanitized() {
        AutoSaveRetention::OneDay => t.opt_retention_1d,
        AutoSaveRetention::SevenDays => t.opt_retention_7d,
        AutoSaveRetention::ThirtyDays => t.opt_retention_30d,
        AutoSaveRetention::Forever => t.opt_retention_forever,
        AutoSaveRetention::Unknown => unreachable!(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModalKeyAction {
    PassThrough,
    Dismiss,
    Swallow,
}

/// While a confirmation modal is open, only `Escape` dismisses it; every other key (including
/// `Cmd+1..5` category switches and `Cmd+W`) is swallowed so modal isolation is preserved.
fn modal_key_action(has_pending_confirmation: bool, physical_key: PhysicalKey) -> ModalKeyAction {
    if !has_pending_confirmation {
        return ModalKeyAction::PassThrough;
    }
    if matches!(physical_key, PhysicalKey::Code(KeyCode::Escape)) {
        ModalKeyAction::Dismiss
    } else {
        ModalKeyAction::Swallow
    }
}

/// Truncates an overly long filename in the middle so a single preview bullet stays on one line.
fn truncate_preview_filename(name: &str, max_chars: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars || max_chars < 8 {
        return name.to_string();
    }
    let tail_len = (max_chars / 3).max(6);
    let head_len = max_chars.saturating_sub(tail_len + 1);
    let head: String = chars[..head_len].iter().collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!("{head}…{tail}")
}

/// Formats up to 4 candidate filenames for the danger confirmation modal so it stays compact
/// even at the minimum window height.
fn format_candidate_preview(entries: &[AutoSaveEntry]) -> String {
    const MAX_SHOWN: usize = 4;
    const MAX_NAME_CHARS: usize = 44;
    let mut lines = String::new();
    for entry in entries.iter().take(MAX_SHOWN) {
        lines.push_str("• ");
        lines.push_str(&truncate_preview_filename(&entry.file_name, MAX_NAME_CHARS));
        lines.push('\n');
    }
    if entries.len() > MAX_SHOWN {
        lines.push_str(&i18n::fill(
            i18n::t().auto_save_confirm_more_files,
            &[&(entries.len() - MAX_SHOWN)],
        ));
        lines.push('\n');
    }
    lines
}

pub fn primary_modifier(modifiers: ModifiersState) -> bool {
    if cfg!(windows) {
        modifiers.control_key()
    } else {
        modifiers.super_key()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::ShortcutConfig;

    #[test]
    fn enter_and_escape_map_to_bindable_keys() {
        assert_eq!(
            physical_key_to_shortcut_key(KeyCode::Enter),
            Some(ShortcutKey::Enter)
        );
        assert_eq!(
            physical_key_to_shortcut_key(KeyCode::NumpadEnter),
            Some(ShortcutKey::Enter)
        );
        assert_eq!(
            physical_key_to_shortcut_key(KeyCode::Escape),
            Some(ShortcutKey::Escape)
        );
        let primary_mod = if cfg!(windows) {
            ModifiersState::CONTROL
        } else {
            ModifiersState::SUPER
        };
        let save = key_event_to_binding(PhysicalKey::Code(KeyCode::KeyS), primary_mod);
        assert_eq!(save, Some(ShortcutConfig::default().capture_save));
        let enter =
            key_event_to_binding(PhysicalKey::Code(KeyCode::Enter), ModifiersState::empty());
        assert_eq!(enter, Some(ShortcutConfig::default().capture_copy));
    }

    #[test]
    fn candidate_preview_truncates_beyond_four_files() {
        let make = |n: usize| AutoSaveEntry {
            path: std::path::PathBuf::from(format!(
                "/tmp/Schim_auto_capture_20261201_10000{n}.png"
            )),
            file_name: format!("Schim_auto_capture_20261201_10000{n}.png"),
            size_bytes: 128,
            modified: None,
        };
        let short_entries: Vec<_> = (0..3).map(make).collect();
        let short_text = format_candidate_preview(&short_entries);
        assert_eq!(short_text.lines().count(), 3);

        let long_entries: Vec<_> = (0..6).map(make).collect();
        let long_text = format_candidate_preview(&long_entries);
        assert_eq!(long_text.lines().count(), 5);
        assert!(long_text.contains('2'));
    }

    #[test]
    fn shorten_retention_cancel_reverts_config_and_confirm_applies_and_cleans() {
        use std::fs::{self, File, FileTimes};
        use std::time::{Duration, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "schim-shorten-modal-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();

        let now = SystemTime::now();
        let old_time = now - Duration::from_secs(10 * 86_400);
        let fresh_time = now - Duration::from_secs(2 * 86_400);
        let expired_path = dir.join("Schim_auto_capture_20261201_100000.png");
        let fresh_path = dir.join("Schim_auto_capture_20261216_100000.png");
        let manual_path = dir.join("Schim_1734520000.png");

        for (p, mtime) in [
            (&expired_path, old_time),
            (&fresh_path, fresh_time),
            (&manual_path, old_time),
        ] {
            let f = File::create(p).unwrap();
            fs::write(p, b"imgdata").unwrap();
            f.set_times(FileTimes::new().set_modified(mtime)).unwrap();
        }

        let mut cfg = AppConfig::default();
        cfg.auto_save.directory = dir.clone();
        cfg.auto_save.retention = AutoSaveRetention::ThirtyDays;

        // 1. Shortening from 30d -> 7d with an expired auto-save asks for confirmation
        //    without mutating cfg yet.
        let plan = match select_auto_save_retention(&mut cfg, AutoSaveRetention::SevenDays, now) {
            RetentionSelectionOutcome::NeedsConfirmation { detail, plan } => {
                assert!(detail.contains("Schim_auto_capture_20261201_100000.png"));
                plan
            }
            _ => panic!("expected NeedsConfirmation when expired auto-saves exist"),
        };
        assert_eq!(cfg.auto_save.retention, AutoSaveRetention::ThirtyDays);

        // 2. Cancelling restores/keeps 30d, emits status message, and deletes nothing.
        let status = cancel_pending_auto_save_cleanup(&mut cfg, plan).expect("cancel status");
        assert!(!status.is_empty());
        assert_eq!(cfg.auto_save.retention, AutoSaveRetention::ThirtyDays);
        assert!(expired_path.exists());
        assert!(fresh_path.exists());
        assert!(manual_path.exists());

        // 3. Re-triggering and confirming applies 7d and cleans only the expired auto-save file.
        let plan2 = match select_auto_save_retention(&mut cfg, AutoSaveRetention::SevenDays, now) {
            RetentionSelectionOutcome::NeedsConfirmation { plan, .. } => plan,
            _ => panic!("expected NeedsConfirmation"),
        };
        let updated = confirm_pending_auto_save_cleanup(&mut cfg, plan2).expect("updated config");
        assert_eq!(cfg.auto_save.retention, AutoSaveRetention::SevenDays);
        assert_eq!(updated.auto_save.retention, AutoSaveRetention::SevenDays);

        let report = schim_core::execute_cleanup(&dir, plan2.scope, now).unwrap();
        assert_eq!(report.deleted_files, 1);
        assert!(!expired_path.exists());
        assert!(fresh_path.exists());
        assert!(manual_path.exists());

        // 4. Shortening from 7d -> 1d when 0 files are older than 1d applies immediately?
        //    fresh_path is 2d old so 7d -> 1d asks again; removing it first should apply immediately.
        fs::remove_file(&fresh_path).unwrap();
        assert!(matches!(
            select_auto_save_retention(&mut cfg, AutoSaveRetention::OneDay, now),
            RetentionSelectionOutcome::Applied
        ));
        assert_eq!(cfg.auto_save.retention, AutoSaveRetention::OneDay);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shorten_retention_scan_failure_preserves_previous_retention() {
        use std::fs;
        use std::time::UNIX_EPOCH;

        let root = std::env::temp_dir().join(format!(
            "schim-shorten-scan-fail-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let not_a_dir = root.join("regular_file");
        fs::write(&not_a_dir, b"blocker").unwrap();

        let mut cfg = AppConfig::default();
        cfg.auto_save.directory = not_a_dir;
        cfg.auto_save.retention = AutoSaveRetention::ThirtyDays;

        let outcome =
            select_auto_save_retention(&mut cfg, AutoSaveRetention::OneDay, SystemTime::now());
        assert!(matches!(outcome, RetentionSelectionOutcome::ScanFailed(_)));
        assert_eq!(cfg.auto_save.retention, AutoSaveRetention::ThirtyDays);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn modal_key_action_blocks_all_non_escape_keys_including_category_shortcuts() {
        assert_eq!(
            modal_key_action(true, PhysicalKey::Code(KeyCode::Escape)),
            ModalKeyAction::Dismiss
        );
        for blocked in [
            KeyCode::Digit1,
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit5,
            KeyCode::KeyW,
            KeyCode::Enter,
        ] {
            assert_eq!(
                modal_key_action(true, PhysicalKey::Code(blocked)),
                ModalKeyAction::Swallow,
                "expected {blocked:?} to be swallowed while confirmation modal is open"
            );
        }
        assert_eq!(
            modal_key_action(false, PhysicalKey::Code(KeyCode::Digit2)),
            ModalKeyAction::PassThrough
        );
    }

    #[test]
    fn candidate_preview_truncates_very_long_filenames_with_ellipsis() {
        let long_name = format!("Schim_auto_capture_20261201_100000_{}.png", "x".repeat(60));
        let entry = AutoSaveEntry {
            path: std::path::PathBuf::from(format!("/tmp/{long_name}")),
            file_name: long_name.clone(),
            size_bytes: 256,
            modified: None,
        };
        let preview = format_candidate_preview(&[entry]);
        let line = preview.lines().next().unwrap();
        assert!(line.contains('…'));
        assert!(line.ends_with(".png"));
        assert!(line.chars().count() <= 48);
    }
}
