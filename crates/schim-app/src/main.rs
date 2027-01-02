//! Schim desktop agent for macOS and Windows.

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod auto_save;
mod barcode;
mod capture_session;
mod components;
mod config;
mod countdown;
mod editor_helpers;
mod floating;
mod hover_tooltip;
#[cfg(target_os = "macos")]
mod large_alloc;
mod logging;
mod ocr_job;
#[cfg(target_os = "macos")]
mod ocr_worker;
mod toolbar_input;
mod translate;
mod translation_ui;
#[cfg(not(target_os = "macos"))]
mod ocr_worker {
    // Only Vision needs the subprocess and its Unix pipe protocol.
    pub fn provider() -> &'static dyn schim_pal::OcrProvider {
        static OCR: std::sync::LazyLock<Box<dyn schim_pal::OcrProvider>> =
            std::sync::LazyLock::new(schim_pal::platform::default_ocr);
        OCR.as_ref()
    }
}
mod pin_window;
mod recording_session;
mod scroll_pin;
mod scroll_session;
mod settings_window;
mod updater;
mod whats_new_window;

use std::collections::HashMap;
use std::fs;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use capture_session::{CaptureIntent, CaptureSession, SessionAction};
use config::{AppConfig, BootSnapshot, ConfigChange};
use hover_tooltip::TooltipPoll;
use pin_window::{PinEventOutcome, PinWindow};
use recording_session::{
    RecordingDoneHud, RecordingDoneOutcome, RecordingHudAnchor, RecordingHudOutcome,
    RecordingPrefs, RecordingSession,
};
use schim_core::{
    AnnotationNode, ArrowStyle, AvailableUpdate, ColorRgba, ComponentRegistry, FilterRegion,
    GITHUB_RELEASES_PAGE_URL, PhysicalRect, PointF, PostUpdateRecord, RecordingFormatPref, RectF,
    RgbaFrame, SchimDocument, SettingsCategory, ShortcutError, ShortcutSlot, StrokeFillStyle,
    TextStyle, UpdateStatus, ensure_screenshot_extension, i18n, write_screenshot_bytes,
};
use schim_gif::{GifConfig, GifEncoder};
#[cfg(target_os = "macos")]
use schim_pal::OcrProvider;
use schim_pal::paths::pretty_display_path;
use schim_pal::platform::{
    PlatformGlobalHotkeys, PlatformStatusBar, PlatformStatusToast, choose_directory_dialog,
    choose_save_file_dialog, configure_capture_overlay_window, default_capturer, default_clipboard,
    has_screen_capture_permission, open_file_in_default_app, open_screen_recording_settings,
    open_url_in_browser, release_free_heap_memory, show_capture_input_window,
};
use schim_pal::{
    CaptureOptions, OcrHints, PalError, RecordingFormat, ScreenCapturer, SystemAction,
};
use schim_render::{
    DirectoryTarget, FilterPipelineCache, GpuContext, TextEngine, export_document_png,
    export_document_rgba, set_preferred_gpu_power,
};
use scroll_session::{ScrollAutoSave, ScrollCapturePrefs, ScrollCaptureSession, ScrollHudOutcome};
use settings_window::{SettingsOutcome, SettingsWindow};
use whats_new_window::{WhatsNewOutcome, WhatsNewWindow};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

#[cfg(target_os = "macos")]
#[global_allocator]
static GLOBAL: large_alloc::LargeMmapAlloc = large_alloc::LargeMmapAlloc;

#[cfg(target_os = "macos")]
fn build_event_loop(show_in_dock: bool) -> EventLoop<AppUserEvent> {
    use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
    let policy = if show_in_dock {
        ActivationPolicy::Regular
    } else {
        ActivationPolicy::Accessory
    };
    EventLoop::<AppUserEvent>::with_user_event()
        .with_activation_policy(policy)
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(true)
        .build()
        .expect("failed to build winit macOS event loop")
}

#[cfg(not(target_os = "macos"))]
fn build_event_loop(_show_in_dock: bool) -> EventLoop<AppUserEvent> {
    EventLoop::<AppUserEvent>::with_user_event()
        .build()
        .expect("failed to build winit event loop")
}

#[derive(Clone, Copy)]
enum Shutdown {
    Quit,
    Restart,
}

#[derive(Debug)]
enum CaptureOutput {
    File(std::path::PathBuf),
    SavedAs(std::path::PathBuf),
    Recording {
        path: std::path::PathBuf,
        format: RecordingFormat,
        hud_anchor: Option<RecordingHudAnchor>,
    },
    Png(Vec<u8>),
}

#[derive(Debug)]
struct PublishedRecording {
    path: std::path::PathBuf,
    format: RecordingFormat,
    hud_anchor: Option<RecordingHudAnchor>,
    state: schim_core::recording::RecordingClipboardState,
}

impl CaptureOutput {
    fn publish(
        self,
        clipboard: &dyn schim_pal::ClipboardProvider,
        latest: bool,
        original_version: Option<isize>,
        copy_recording_to_clipboard: bool,
    ) -> Result<Option<PublishedRecording>, PalError> {
        match self {
            Self::File(path) => {
                tracing::info!(path = %path.display(), "saved capture");
                if latest && clipboard.change_count() == original_version {
                    clipboard.copy_text(&path.to_string_lossy())?;
                }
                Ok(None)
            }
            Self::SavedAs(path) => {
                tracing::info!(path = %path.display(), "saved capture via Save As");
                Ok(None)
            }
            Self::Png(bytes) => {
                if latest && clipboard.change_count() == original_version {
                    clipboard.copy_png_bytes(&bytes)?;
                }
                Ok(None)
            }
            Self::Recording {
                path,
                format,
                hud_anchor,
            } => {
                tracing::info!(path = %path.display(), ?format, "saved recording");
                let state = if schim_core::recording::should_copy_recording_on_finish(
                    copy_recording_to_clipboard,
                    latest,
                    clipboard.change_count(),
                    original_version,
                ) {
                    match clipboard.copy_file_url(&path) {
                        Ok(()) => {
                            tracing::info!(
                                path = %path.display(),
                                "copied recording file URL to clipboard"
                            );
                            schim_core::recording::RecordingClipboardState::SavedAndCopied
                        }
                        Err(e) => {
                            tracing::error!(
                                error = %e,
                                path = %path.display(),
                                "could not copy recording file URL to clipboard"
                            );
                            schim_core::recording::RecordingClipboardState::CopyFailed
                        }
                    }
                } else if copy_recording_to_clipboard {
                    schim_core::recording::RecordingClipboardState::CopySkipped
                } else {
                    schim_core::recording::RecordingClipboardState::Saved
                };
                Ok(Some(PublishedRecording {
                    path,
                    format,
                    hud_anchor,
                    state,
                }))
            }
        }
    }
}

#[derive(Debug)]
enum AppUserEvent {
    Action(SystemAction, Instant),
    Preview(u64, Instant, schim_pal::CapturePreview),
    Captured(u64, Instant, Result<CaptureSnapshot, PalError>),
    TickRecordingHud,
    OutputReady {
        id: u64,
        clipboard_version: Option<isize>,
        notify_save_status: bool,
        output: Result<CaptureOutput, String>,
    },
    TickScrollHud,
    PinCompressed {
        window: WindowId,
        source: std::sync::Weak<RgbaFrame>,
        store: Option<schim_core::BaseFrameStore>,
    },
    /// A background OCR run finished (see `ocr_job`).
    OcrDone(Box<ocr_job::OcrDone>),
    /// Progress or completion from the background update checker / installer.
    Update(Box<updater::UpdateEvent>),
    /// Progress or completion from a user-confirmed optional component download.
    Component(Box<components::ComponentEvent>),
    /// Background auto-save write or startup cleanup completed.
    AutoSaveFinished(Box<auto_save::AutoSaveEvent>),
}

#[cfg(any(windows, test))]
fn acquire_instance<T>(
    mut retries: u32,
    mut open: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    loop {
        match open() {
            Err(e) if retries > 0 && e.raw_os_error() == Some(32) => {
                retries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}
#[test]
fn restart_waits_only_for_sharing_violation() {
    let mut attempts = 0;
    acquire_instance(1, || {
        attempts += 1;
        if attempts == 1 {
            Err(std::io::Error::from_raw_os_error(32))
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert_eq!(attempts, 2);
    assert!(acquire_instance::<()>(0, || Err(std::io::Error::from_raw_os_error(32))).is_err());
}
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(target_os = "macos")]
    if args.iter().any(|a| a == ocr_worker::WORKER_FLAG) {
        return ocr_worker::run_worker();
    }
    if args.iter().any(|a| a == "--self-test") {
        logging::init(&config::LogConfig::default());
        return match run_self_test() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("SCHIM SELF-TEST FAILED: {e}");
                ExitCode::FAILURE
            }
        };
    }

    #[cfg(windows)]
    let _instance = {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = schim_pal::paths::default_log_dir();
        let restart = args.iter().any(|arg| arg == "--restart");
        match std::fs::create_dir_all(&dir).and_then(|_| {
            acquire_instance(if restart { 200 } else { 0 }, || {
                std::fs::File::options()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .share_mode(0)
                    .open(dir.join("instance.lock"))
            })
        }) {
            Ok(lock) => lock,
            Err(e) if !restart && e.raw_os_error() == Some(32) => return ExitCode::SUCCESS,
            Err(e) => {
                schim_pal::platform::show_warning_alert("Schim", &e.to_string());
                return ExitCode::FAILURE;
            }
        }
    };
    let immediate_capture = args.iter().any(|a| a == "--capture");
    let open_settings_on_start = args.iter().any(|a| a == "--settings");
    let config = AppConfig::load_or_default();
    schim_pal::platform::network::set_proxy(&config.network_proxy);
    translate::set_config(&config.translation);
    logging::init(&config.logging);
    set_preferred_gpu_power(config.gpu_power_preference);
    config.apply_language();
    if config.storage_error {
        tracing::error!(
            "settings load blocked; check config syntax or vault permissions and reload"
        );
    } else {
        tracing::info!(mode=?config.network_proxy.mode, provider=config.translation.engine,
            services=1+config.translation_services.len(), "settings loaded");
    }
    config.ensure_exists_on_disk();
    tracing::info!(
        dock = config.show_in_dock,
        gpu = ?config.gpu_power_preference,
        "Schim started"
    );

    let event_loop = build_event_loop(config.show_in_dock);
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    let mut app = SchimApp::new(config, proxy, immediate_capture, open_settings_on_start);
    if let Err(e) = event_loop.run_app(&mut app) {
        tracing::error!(error = %e, "event loop exited with error");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

struct ResetSnapshot {
    page: Option<SettingsCategory>,
    expires: Instant,
    config: Option<Box<AppConfig>>,
}

#[derive(Debug)]
struct CaptureSnapshot {
    frames: Vec<schim_pal::CapturedDisplayFrame>,
    windows: Vec<schim_core::WindowRectInfo>,
}

#[derive(Debug, PartialEq)]
enum BufferedInput {
    Window(WindowId, WindowEvent),
    #[cfg(target_os = "macos")]
    Confirm,
}

struct PendingCapture {
    id: u64,
    started: Instant,
    intent: CaptureIntent,
    previews: HashMap<WindowId, schim_pal::platform::FreezeLayer>,
    priority: Option<schim_core::DisplayId>,
    pointer: Option<schim_core::PointF>,
    overlays: Vec<(schim_core::MonitorInfo, Arc<Window>)>,
    input: Vec<BufferedInput>,
    #[cfg(target_os = "macos")]
    startup_keys: Option<schim_pal::platform::CaptureStartupKeys>,
}

impl PendingCapture {
    fn can_confirm(&self) -> bool {
        self.input.iter().all(|input| {
            matches!(input, BufferedInput::Window(_, event)
            if !matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::KeyboardInput { .. }))
        })
    }

    fn buffer(&mut self, id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CursorMoved { .. } => {
                // winit emits a position before each click. Never coalesce across
                // a button transition, modifier change or display boundary.
                if let Some(BufferedInput::Window(last_id, last @ WindowEvent::CursorMoved { .. })) =
                    self.input.last_mut()
                    && *last_id == id
                {
                    *last = event;
                    return;
                }
            }
            WindowEvent::KeyboardInput { ref event, .. }
                if event.state.is_pressed()
                    && !event.repeat
                    && event.logical_key == winit::keyboard::NamedKey::Enter
                    && self.can_confirm() => {}
            WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::ModifiersChanged(_) => {}
            _ => return,
        }
        self.input.push(BufferedInput::Window(id, event));
    }
}

// Keep font state and display filters only during a short burst of screenshots.
// Neither cache holds the device, capture surfaces or desktop pixels.
const CAPTURE_CACHE_IDLE: Duration = Duration::from_secs(8);

struct SchimApp {
    countdown: Option<countdown::Countdown>,
    pending_capture: Option<PendingCapture>,
    #[cfg(target_os = "macos")]
    capture_focus: Option<schim_pal::platform::CaptureFocus>,
    capture_generation: u64,
    reset_snapshot: Option<ResetSnapshot>,
    config: AppConfig,
    boot_config: BootSnapshot,
    proxy: EventLoopProxy<AppUserEvent>,
    immediate_capture: bool,
    open_settings_on_start: bool,
    gpu: Option<Arc<GpuContext>>,
    filters: Option<FilterPipelineCache>,
    text_engine: Option<TextEngine>,
    tray: Option<PlatformStatusBar>,
    status_toast: Option<(PlatformStatusToast, Instant)>,
    hotkeys: Option<PlatformGlobalHotkeys>,
    hotkey_conflicts: Vec<ShortcutSlot>,
    capturer: Arc<dyn ScreenCapturer>,
    capture_cache_expires: Option<Instant>,
    capture_sessions: HashMap<WindowId, CaptureSession>,
    scroll_pins: HashMap<WindowId, scroll_pin::ScrollPin>,
    pins: HashMap<WindowId, PinWindow>,
    compressing_pin: bool,
    latest_output: u64,
    pending_outputs: usize,
    shutdown: Option<Shutdown>,
    recording: Option<RecordingSession>,
    recording_done: Option<RecordingDoneHud>,
    scroll_capture: Option<ScrollCaptureSession>,
    settings_win: Option<SettingsWindow>,
    whats_new_win: Option<WhatsNewWindow>,
    app_version: String,
    update_status: UpdateStatus,
    update_cancel: Option<Arc<AtomicBool>>,
    post_update_record: Option<PostUpdateRecord>,
    notes_request_id: u64,
    components: components::ComponentManager,
    startup_update_checked: bool,
    startup_auto_save_cleaned: bool,
    last_auto_save_cleanup: Option<Instant>,
    next_doc_id: u64,
}

impl SchimApp {
    fn handle_settings_outcome(&mut self, event_loop: &ActiveEventLoop, outcome: SettingsOutcome) {
        match outcome {
            SettingsOutcome::None => {}
            SettingsOutcome::Redraw => {
                if let Some(sw) = &self.settings_win {
                    sw.window.request_redraw();
                }
            }
            SettingsOutcome::ConfigUpdated(..) | SettingsOutcome::UndoRequested => {
                let (new_cfg, change) = if let SettingsOutcome::ConfigUpdated(cfg, change) = outcome
                {
                    if matches!(change, ConfigChange::ResetPage(_) | ConfigChange::ResetAll) {
                        self.reset_snapshot = Some(ResetSnapshot {
                            page: if let ConfigChange::ResetPage(page) = change {
                                Some(page)
                            } else {
                                None
                            },
                            expires: Instant::now() + Duration::from_secs(3600),
                            config: Some(Box::new(self.config.clone())),
                        });
                    }
                    (cfg, change)
                } else {
                    let Some(snapshot) = &mut self.reset_snapshot else {
                        return;
                    };
                    if Instant::now() >= snapshot.expires {
                        return;
                    }
                    let Some(old) = snapshot.config.take() else {
                        return;
                    };
                    let restored = if let Some(page) = snapshot.page {
                        let mut current = self.config.clone();
                        current.restore_page(page, *old);
                        current
                    } else {
                        *old
                    };
                    self.reset_snapshot = None;
                    (restored, ConfigChange::Undo)
                };
                let logging_changed = new_cfg.logging != self.config.logging;
                let lang_changed = new_cfg.language != self.config.language;
                let channel_changed =
                    new_cfg.include_prereleases != self.config.include_prereleases;
                let (conflicts, saved) = self.apply_config(new_cfg, change);
                if saved.is_ok() && matches!(change, ConfigChange::Edit) {
                    tracing::info!("settings updated and saved to config.toml");
                }
                if let Some(sw) = &mut self.settings_win {
                    if lang_changed {
                        sw.refresh_title();
                        sw.set_status(i18n::t().settings_status_pref_saved.to_string(), false);
                    }
                    if matches!(change, ConfigChange::ResetAll | ConfigChange::ResetPage(_)) {
                        let t = i18n::t();
                        let status = if self.config.needs_restart_since(&self.boot_config) {
                            t.settings_status_pref_restart
                        } else if matches!(change, ConfigChange::ResetAll) {
                            t.settings_status_reset_all
                        } else {
                            t.settings_status_reset
                        };
                        sw.set_status(status.to_string(), false);
                    }
                    if matches!(change, ConfigChange::Undo) {
                        sw.sync_from_app(
                            self.config.clone(),
                            conflicts.clone(),
                            i18n::t().undo_done.to_string(),
                            false,
                        );
                    }
                    if logging_changed {
                        sw.refresh_usage();
                    }
                    sw.show_save_result(saved);
                    sw.set_os_conflicts(conflicts);
                    sw.refresh_logs_if_needed();
                    sw.window.request_redraw();
                }
                if matches!(change, ConfigChange::ServicesSaved)
                    && let Some(next) = self
                        .settings_win
                        .as_mut()
                        .and_then(SettingsWindow::resume_action)
                {
                    self.handle_settings_outcome(event_loop, next);
                }
                if channel_changed && !self.update_status.is_busy() {
                    self.start_update_check(false, None);
                }
            }
            SettingsOutcome::ChooseDirectoryRequested(target) => {
                let initial = self.target_dir_ref(target).to_path_buf();
                if let Some(chosen) = choose_directory_dialog(Some(&initial)) {
                    if target == DirectoryTarget::AutoSaveDir
                        && let Err(err) = schim_core::validate_writable_directory(&chosen)
                    {
                        tracing::warn!(
                            dir = %chosen.display(),
                            error = %err,
                            "rejected unwritable auto-save directory"
                        );
                        if let Some(sw) = &mut self.settings_win {
                            sw.set_status(
                                i18n::fill(i18n::t().auto_save_dir_invalid, &[&err]),
                                true,
                            );
                        }
                        return;
                    }
                    self.set_target_dir(target, chosen.clone());
                    let (conflicts, saved) =
                        self.apply_config(self.config.clone(), ConfigChange::Edit);
                    let msg = if target == DirectoryTarget::AutoSaveDir
                        && schim_core::paths_refer_to_same_dir(&chosen, &self.config.save_directory)
                    {
                        i18n::fill(
                            i18n::t().auto_save_dir_same_as_save,
                            &[&pretty_display_path(&chosen)],
                        )
                    } else {
                        i18n::fill(
                            i18n::t().settings_status_dir_updated,
                            &[&pretty_display_path(&chosen)],
                        )
                    };
                    tracing::info!(dir = %chosen.display(), "updated directory setting");
                    if let Some(sw) = &mut self.settings_win {
                        sw.sync_from_app(self.config.clone(), conflicts, msg, false);
                        sw.show_save_result(saved);
                    }
                }
            }
            SettingsOutcome::OpenDirectoryRequested(target) => {
                let dir = self.target_dir_ref(target).to_path_buf();
                if let Err(err) = fs::create_dir_all(&dir) {
                    tracing::warn!(dir = %dir.display(), error = %err, "failed to open directory");
                    if let Some(sw) = &mut self.settings_win {
                        let msg = if target == DirectoryTarget::AutoSaveDir {
                            i18n::fill(i18n::t().auto_save_status_scan_failed, &[&err])
                        } else {
                            i18n::fill(
                                i18n::t().settings_status_open_dir_failed,
                                &[&pretty_display_path(&dir), &err],
                            )
                        };
                        sw.set_status(msg, true);
                    }
                } else {
                    open_file_in_default_app(&dir);
                }
            }
            SettingsOutcome::OpenLogFileRequested => {
                let log_path = logging::log_file_path();
                if let Some(parent) = log_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if log_path.exists() {
                    open_file_in_default_app(&log_path);
                } else if let Some(parent) = log_path.parent() {
                    open_file_in_default_app(parent);
                }
            }
            SettingsOutcome::CopyLogsRequested => {
                let text = if let Some(sw) = &self.settings_win {
                    logging::format_entries_plain(sw.current_logs())
                } else {
                    logging::format_entries_plain(&logging::snapshot_entries())
                };
                let copied = default_clipboard().copy_text(&text).is_ok();
                if let Some(sw) = &mut self.settings_win {
                    let t = i18n::t();
                    let message = if copied {
                        t.settings_status_logs_copied
                    } else {
                        t.tr_copy_error
                    };
                    sw.set_status(message.to_owned(), !copied);
                }
            }
            SettingsOutcome::BackupRequested => {
                if let Some(dir) = choose_directory_dialog(None) {
                    let result = self.config.backup(&dir);
                    if let Some(sw) = &mut self.settings_win {
                        let t = i18n::t();
                        match result {
                            Ok(path) => sw.set_status(
                                i18n::fill(t.backup_ok, &[&path.display().to_string()]),
                                false,
                            ),
                            Err(e) => {
                                sw.set_status(i18n::fill(t.backup_failed, &[&e.to_string()]), true)
                            }
                        }
                    }
                }
            }
            SettingsOutcome::ClearLogsRequested => {
                let success = logging::clear();
                if let Some(sw) = &mut self.settings_win {
                    sw.refresh_usage();
                    sw.refresh_logs_if_needed();
                    let msg = if success {
                        i18n::t().settings_status_logs_cleared
                    } else {
                        i18n::t().settings_status_logs_failed
                    };
                    sw.set_status(msg.to_string(), !success);
                }
            }
            SettingsOutcome::CleanAutoSavesRequested(scope, updated_config) => {
                let config_apply =
                    updated_config.map(|new_cfg| self.apply_config(new_cfg, ConfigChange::Edit));
                let res = schim_core::execute_cleanup(
                    &self.config.auto_save.directory,
                    scope,
                    std::time::SystemTime::now(),
                );
                self.last_auto_save_cleanup = Some(Instant::now());
                if let Some(sw) = &mut self.settings_win {
                    sw.refresh_auto_save_summary();
                    let t = i18n::t();
                    match res {
                        Ok(report) if report.failed_files == 0 => {
                            tracing::info!(
                                deleted = report.deleted_files,
                                freed = report.freed_bytes,
                                "cleaned auto-saved screenshots"
                            );
                            let freed = schim_core::format_bytes(report.freed_bytes);
                            sw.set_status(
                                i18n::fill(
                                    t.auto_save_status_cleaned,
                                    &[&report.deleted_files, &freed],
                                ),
                                false,
                            );
                        }
                        Ok(report) => {
                            tracing::warn!(
                                deleted = report.deleted_files,
                                freed = report.freed_bytes,
                                failed = report.failed_files,
                                "partially cleaned auto-saved screenshots"
                            );
                            let freed = schim_core::format_bytes(report.freed_bytes);
                            sw.set_status(
                                i18n::fill(
                                    t.auto_save_status_cleaned_partial,
                                    &[&report.deleted_files, &freed, &report.failed_files],
                                ),
                                true,
                            );
                        }
                        Err(err) => {
                            tracing::error!(error = %err, "auto-save cleanup failed");
                            sw.set_status(
                                i18n::fill(t.auto_save_status_scan_failed, &[&err]),
                                true,
                            );
                        }
                    }
                    if let Some((conflicts, saved)) = config_apply {
                        sw.show_save_result(saved);
                        sw.set_os_conflicts(conflicts);
                    }
                }
            }
            SettingsOutcome::ReloadRequested => {
                self.reload_config_from_disk();
            }
            SettingsOutcome::OpenConfigRequested => {
                self.config.save_best_effort();
                open_file_in_default_app(&AppConfig::config_path());
                if let Some(sw) = &self.settings_win {
                    sw.window.request_redraw();
                }
            }
            SettingsOutcome::CheckForUpdatesRequested => {
                self.start_update_check(false, None);
            }
            SettingsOutcome::InstallUpdateRequested => {
                self.start_update_install();
            }
            SettingsOutcome::CancelUpdateRequested => {
                self.cancel_update_install();
            }
            SettingsOutcome::OpenFeedbackRequested => {
                if !open_url_in_browser(schim_core::GITHUB_FEEDBACK_URL)
                    && let Some(sw) = &mut self.settings_win
                {
                    sw.set_status(i18n::t().settings_status_feedback_failed.to_string(), true);
                }
            }
            SettingsOutcome::OpenReleasePageRequested => {
                let url = self
                    .update_status
                    .release_url()
                    .unwrap_or(GITHUB_RELEASES_PAGE_URL)
                    .to_string();
                if let Err(message) = open_release_page(false, &url, open_url_in_browser)
                    && let Some(sw) = &mut self.settings_win
                {
                    sw.set_status(message, true);
                }
            }
            SettingsOutcome::OpenWhatsNewRequested => {
                self.open_or_focus_whats_new_window(event_loop);
            }
            SettingsOutcome::InstallComponentRequested(idx) => {
                if let Some(id) = self.components.id_at(idx) {
                    let proxy = self.proxy.clone();
                    let res = self.components.start_user_confirmed_install(id, move |ev| {
                        let _ = proxy.send_event(AppUserEvent::Component(Box::new(ev)));
                    });
                    if let Some(sw) = &mut self.settings_win {
                        if let Err(err) = res {
                            let name = self.components.display_name(id).unwrap_or(id);
                            sw.set_status(
                                i18n::fill(i18n::t().comp_status_msg_failed, &[&name, &err]),
                                true,
                            );
                        } else {
                            sw.window.request_redraw();
                        }
                    }
                }
            }
            SettingsOutcome::CancelComponentRequested(idx) => {
                if let Some(id) = self.components.id_at(idx) {
                    self.components.cancel_install(id);
                }
            }
            SettingsOutcome::QuitAppRequested => self.begin_shutdown(Shutdown::Quit, event_loop),
            SettingsOutcome::RestartAppRequested => {
                self.begin_shutdown(Shutdown::Restart, event_loop);
            }
            SettingsOutcome::CloseWindow => {
                self.settings_win = None;
                self.release_gpu_memory_if_idle();
            }
        }
    }

    fn new(
        config: AppConfig,
        proxy: EventLoopProxy<AppUserEvent>,
        immediate_capture: bool,
        open_settings_on_start: bool,
    ) -> Self {
        let boot_config = config.boot_snapshot();
        Self {
            config,
            boot_config,
            proxy,
            immediate_capture,
            open_settings_on_start,
            gpu: None,
            filters: None,
            text_engine: None,
            tray: None,
            status_toast: None,
            hotkeys: None,
            hotkey_conflicts: Vec::new(),
            capturer: default_capturer().into(),
            capture_cache_expires: None,
            countdown: None,
            pending_capture: None,
            #[cfg(target_os = "macos")]
            capture_focus: None,
            capture_generation: 0,
            capture_sessions: HashMap::new(),
            scroll_pins: HashMap::new(),
            pins: HashMap::new(),
            compressing_pin: false,
            latest_output: 0,
            pending_outputs: 0,
            shutdown: None,
            recording: None,
            recording_done: None,
            scroll_capture: None,
            reset_snapshot: None,
            settings_win: None,
            whats_new_win: None,
            app_version: updater::current_runtime_version().to_string(),
            update_status: UpdateStatus::Idle,
            update_cancel: None,
            post_update_record: updater::load_post_update_record(),
            notes_request_id: 0,
            components: components::ComponentManager::new(ComponentRegistry::builtin()),
            startup_update_checked: false,
            startup_auto_save_cleaned: false,
            last_auto_save_cleanup: None,
            next_doc_id: 1,
        }
    }

    fn compress_next_pin(&mut self) {
        if self.compressing_pin {
            return;
        }
        let Some((window, frame)) = self
            .pins
            .iter_mut()
            .find_map(|(&id, pin)| pin.next_compression_source().map(|frame| (id, frame)))
        else {
            return;
        };
        let proxy = self.proxy.clone();
        let result = std::thread::Builder::new()
            .name("schim-pin-compress".into())
            .spawn(move || {
                let source = Arc::downgrade(&frame);
                let raw_bytes = frame.data.len();
                let mut store = schim_core::BaseFrameStore::from_active(frame);
                let smaller = store.compress_to_cpu().is_ok_and(|bytes| bytes < raw_bytes);
                let _ = proxy.send_event(AppUserEvent::PinCompressed {
                    window,
                    source,
                    store: smaller.then_some(store),
                });
            });
        match result {
            Ok(_) => self.compressing_pin = true,
            Err(e) => tracing::warn!(error = %e, "could not schedule pin compression"),
        }
    }

    fn ensure_gpu(&mut self) -> Result<Arc<GpuContext>, String> {
        if let Some(gpu) = &self.gpu {
            return Ok(Arc::clone(gpu));
        }
        let gpu = GpuContext::global().map_err(|e| e.to_string())?;
        self.filters = Some(FilterPipelineCache::new(Arc::clone(&gpu)));
        self.gpu = Some(Arc::clone(&gpu));
        Ok(gpu)
    }

    fn start_capture_session(
        &mut self,
        event_loop: &ActiveEventLoop,
        intent: CaptureIntent,
        started: Instant,
    ) {
        if self.countdown.take().is_some() {
            self.status_toast = None;
        }
        if self.pending_capture.is_some() || !self.capture_sessions.is_empty() {
            return;
        }
        self.recording_done = None;
        self.capture_generation += 1;
        let id = self.capture_generation;
        let trace = schim_pal::CaptureTrace { id, started };
        self.expire_capture_cache(Instant::now());
        let dispatch = trace.elapsed_us();
        if !has_screen_capture_permission() {
            self.capturer = default_capturer().into();
            open_screen_recording_settings();
            return;
        }
        let permitted = trace.elapsed_us();
        let topology = match self.capturer.displays() {
            Ok(t) => t,
            Err(e) => {
                tracing::error!(error = %e, "failed to enumerate displays");
                return;
            }
        };
        let location = schim_pal::platform::pointer_location(&topology);
        let priority = location.map(|(id, _)| id);
        let window_snap = self.config.window_snap;
        let capture_options = CaptureOptions {
            show_cursor: matches!(intent, CaptureIntent::Standard)
                && self.config.show_capture_cursor,
        };

        let enumerated = trace.elapsed_us();
        #[cfg(target_os = "macos")]
        let focus = schim_pal::platform::CaptureFocus::begin(trace);
        // Install the actual selection windows before GPU setup or pixel acquisition.
        let mut overlays = Vec::new();
        let mut excluded = Vec::new();
        let mut order: Vec<_> = topology.monitors.iter().collect();
        order.sort_by_key(|m| Some(m.id) != priority);
        for monitor in order {
            let attrs = Window::default_attributes()
                .with_title("Schim Capture Overlay")
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_visible(false)
                .with_inner_size(LogicalSize::new(
                    monitor.logical_rect.width,
                    monitor.logical_rect.height,
                ))
                .with_position(LogicalPosition::new(
                    monitor.logical_rect.x,
                    monitor.logical_rect.y,
                ));

            #[cfg(target_os = "macos")]
            let attrs = {
                use winit::platform::macos::WindowAttributesExtMacOS;
                attrs.with_accepts_first_mouse(true)
            };
            let window = match event_loop.create_window(attrs) {
                Ok(w) => Arc::new(w),
                Err(e) => {
                    tracing::error!(error = %e, "failed to create overlay window");
                    return;
                }
            };

            match show_capture_input_window(&*window, monitor.logical_rect) {
                Ok(id) => excluded.push(id),
                Err(e) => {
                    tracing::error!(error = %e, "failed to show capture overlay");
                    return;
                }
            }
            if !capture_options.show_cursor {
                window.set_cursor(winit::window::CursorIcon::Crosshair);
            }
            if priority == Some(monitor.id) {
                tracing::debug!(
                    capture = id,
                    display = monitor.id.0,
                    us = trace.elapsed_us(),
                    "capture pointer window ordered"
                );
            }
            overlays.push((monitor.clone(), window));
        }
        if overlays.is_empty() {
            return;
        }
        let ordered = trace.elapsed_us();
        #[cfg(target_os = "macos")]
        let startup_keys = self.hotkeys.as_ref().map(|h| h.capture_startup_keys(trace));
        tracing::info!(
            capture = id,
            us = ordered,
            dispatch_us = dispatch,
            permission_us = permitted - dispatch,
            topology_us = enumerated - permitted,
            overlays_us = ordered - enumerated,
            "capture input windows ordered"
        );
        let proxy = self.proxy.clone();
        // An app-wide exclusion is safe only when no other Schim window
        // (notably a pin) should be visible in the screenshot.
        let exclude_app = (self.pins.is_empty() && self.scroll_pins.is_empty())
            && self.settings_win.is_none()
            && self.whats_new_win.is_none()
            && self.recording.is_none()
            && self.recording_done.is_none()
            && self.scroll_capture.is_none();
        tracing::debug!(
            capture = id,
            priority = ?priority.map(|d| d.0),
            pins = self.pins.len(),
            settings = self.settings_win.is_some(),
            whats_new = self.whats_new_win.is_some(),
            recording = self.recording.is_some(),
            scroll = self.scroll_capture.is_some(),
            show_cursor = capture_options.show_cursor,
            exclude_app,
            "capture exclusion policy"
        );
        let capturer = Arc::clone(&self.capturer);
        let worker = std::thread::Builder::new()
            .name("schim-capture".into())
            .spawn(move || {
                let worker_start = trace.elapsed_us();
                let windows = if window_snap {
                    capturer.window_hierarchy().unwrap_or_else(|_| {
                        tracing::warn!(
                            capture = id,
                            "window enumeration failed; manual selection available"
                        );
                        Vec::new()
                    })
                } else {
                    Vec::new()
                };
                let hierarchy = trace.elapsed_us();
                let preview = |frame| {
                    let _ = proxy.send_event(AppUserEvent::Preview(id, Instant::now(), frame));
                };
                let feedback = schim_pal::CaptureFeedback {
                    priority,
                    preview: &preview,
                };
                let result = capturer
                    .capture_behind_overlays(
                        &topology,
                        &excluded,
                        exclude_app,
                        capture_options,
                        trace,
                        Some(&feedback),
                    )
                    .map(|frames| CaptureSnapshot { frames, windows });
                tracing::info!(
                    capture = id,
                    us = trace.elapsed_us(),
                    start_us = worker_start,
                    hierarchy_us = hierarchy - worker_start,
                    window_snap,
                    candidates = result.as_ref().map_or(0, |s| s.windows.len()),
                    success = result.is_ok(),
                    "capture worker finished"
                );
                let _ = proxy.send_event(AppUserEvent::Captured(id, Instant::now(), result));
            });
        if let Err(e) = worker {
            tracing::error!(error = %e, "failed to start capture worker");
            return;
        }
        let gpu_start = trace.elapsed_us();
        let reused = self.gpu.is_some();
        if let Err(e) = self.ensure_gpu() {
            self.capturer = default_capturer().into();
            tracing::error!(error = %e, "failed to initialize GPU context");
            return;
        }
        tracing::debug!(
            capture = id,
            start_us = gpu_start,
            gpu_us = trace.elapsed_us() - gpu_start,
            reused,
            "capture gpu setup"
        );
        // Build the font database while the worker is waiting on ScreenCaptureKit.
        let text_start = trace.elapsed_us();
        let text_hit = self.text_engine.is_some();
        self.text_engine.get_or_insert_with(TextEngine::new);
        tracing::debug!(
            capture = id,
            start_us = text_start,
            text_us = trace.elapsed_us() - text_start,
            reused = text_hit,
            "capture text setup"
        );
        self.capture_cache_expires = Some(Instant::now() + CAPTURE_CACHE_IDLE);
        #[cfg(target_os = "macos")]
        {
            self.capture_focus = Some(focus);
        }
        self.pending_capture = Some(PendingCapture {
            id,
            started,
            intent,
            overlays,
            priority,
            pointer: location.map(|(_, pt)| pt),
            previews: HashMap::new(),
            input: Vec::new(),
            #[cfg(target_os = "macos")]
            startup_keys,
        });
    }

    fn cancel_pending_capture(&mut self) {
        if let Some(pending) = &self.pending_capture {
            tracing::debug!(capture = pending.id, "capture cancelled before snapshot");
            self.close_all_capture_sessions();
            self.capturer = default_capturer().into();
            self.release_gpu_memory_if_idle();
        }
    }

    fn finish_capture(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: u64,
        sent: Instant,
        result: Result<CaptureSnapshot, PalError>,
    ) {
        let received = Instant::now();
        // Escape may have cancelled this request and a newer one may already be active.
        let Some(pending) = self.pending_capture.take_if(|p| p.id == id) else {
            tracing::debug!(capture = id, "discarded late capture result");
            return;
        };
        let CaptureSnapshot { frames, windows } = match result {
            Ok(snapshot) => snapshot,
            Err(e) => {
                #[cfg(target_os = "macos")]
                if let Some(focus) = self.capture_focus.take() {
                    focus.restore(pending.overlays.iter().any(|(_, w)| w.has_focus()));
                }
                drop(pending);
                self.release_gpu_memory_if_idle();
                tracing::error!(error = %e, "display capture failed");
                return;
            }
        };
        let Some(gpu) = self.gpu.clone() else {
            #[cfg(target_os = "macos")]
            if let Some(focus) = self.capture_focus.take() {
                focus.restore(pending.overlays.iter().any(|(_, w)| w.has_focus()));
            }
            tracing::warn!(capture = id, "missing GPU for pending snapshot");
            return;
        };
        let PendingCapture {
            started,
            intent,
            overlays,
            mut previews,
            input,
            priority,
            pointer,
            #[cfg(target_os = "macos")]
            startup_keys,
            ..
        } = pending;
        let trace = schim_pal::CaptureTrace { id, started };
        tracing::debug!(
            capture = id,
            elapsed_us = trace.elapsed_us(),
            frames = frames.len(),
            previews = previews.len(),
            "capture snapshot ready"
        );
        logging::capture_memory(id, "frames_ready");
        let setup = trace.elapsed_us();

        for (monitor, window) in overlays {
            let Some(item) = frames.iter().find(|f| f.display_id == monitor.id) else {
                continue;
            };
            let doc_id = self.next_doc_id;
            self.next_doc_id += 1;

            let initial_cursor = pointer.filter(|_| Some(monitor.id) == priority);
            match CaptureSession::new(
                &gpu,
                doc_id,
                trace,
                intent,
                monitor,
                Arc::clone(&window),
                Arc::clone(&item.frame),
                &windows,
                initial_cursor,
                self.config.default_color,
                self.config.stroke_width,
                self.config.color_format,
                self.config.ocr_accuracy.is_accurate(),
                self.config.save_directory.clone(),
                self.config.screenshot_export_options(),
                self.config.auto_save.enabled,
                self.config.shortcuts.clone(),
            ) {
                Ok(session) => {
                    let wid = window.id();
                    window.set_cursor(winit::window::CursorIcon::Crosshair);
                    let session = session.with_preview(previews.remove(&wid));
                    window.request_redraw();
                    self.capture_sessions.insert(wid, session);
                }
                Err(e) => {
                    tracing::error!(error = %e, "failed to create CaptureSession");
                }
            }
        }
        drop(frames);
        drop(gpu);
        // Only the final successful snapshot can transfer keyboard focus. A
        // preview can belong to a partial batch which ScreenCaptureKit retries.
        #[cfg(target_os = "macos")]
        drop(startup_keys);
        #[cfg(target_os = "macos")]
        if let Some(focus) = &self.capture_focus {
            let target = self
                .capture_sessions
                .values()
                .min_by_key(|s| (!s.window.has_focus(), Some(s.monitor.id) != priority));
            let focused = target.is_some_and(|s| {
                focus.take_keyboard(&*s.window).unwrap_or_else(|_| {
                    tracing::warn!(capture = id, "could not focus capture window");
                    false
                })
            });
            if !focused {
                self.close_all_capture_sessions();
                self.release_gpu_memory_if_idle();
                return;
            }
        }
        self.release_gpu_memory_if_idle();
        // Replay only after every display has a session. A release can close all windows.
        let replay = trace.elapsed_us();
        let buffered = input.len();
        for event in input {
            match event {
                BufferedInput::Window(wid, event) => {
                    if self.capture_sessions.contains_key(&wid) {
                        self.window_event(event_loop, wid, event);
                    }
                }
                #[cfg(target_os = "macos")]
                BufferedInput::Confirm => self.confirm_capture_preview(event_loop),
            }
        }
        tracing::debug!(
            capture = id,
            received_at_us = received.duration_since(started).as_micros(),
            event_queue_us = received.duration_since(sent).as_micros(),
            setup_us = replay - setup,
            buffered,
            replay_us = trace.elapsed_us() - replay,
            "capture main thread"
        );
    }

    #[cfg(target_os = "macos")]
    fn confirm_capture_preview(&mut self, event_loop: &ActiveEventLoop) {
        // Activation may still be in flight when the buffered command runs.
        // The hovered preview wins across displays as for a focused Return.
        let Some((&focused, _)) = self
            .capture_sessions
            .iter()
            .max_by_key(|(_, s)| s.window.has_focus())
        else {
            return;
        };
        let window_id = CaptureSession::enter_target(&self.capture_sessions, focused);
        if let Some(session) = self.capture_sessions.get_mut(&window_id) {
            let action = session.confirm_hovered();
            self.apply_capture_action(event_loop, window_id, action);
        }
    }

    fn apply_capture_action(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        action: SessionAction,
    ) {
        let mut pending_auto_save = None;
        if let Some(session) = self.capture_sessions.get_mut(&window_id) {
            pending_auto_save = session.take_auto_save_job();
            if let Some(request) = session.take_ocr_request() {
                self.spawn_ocr(request);
            }
        }
        if let Some(job) = pending_auto_save {
            self.dispatch_auto_save_job(job);
        }

        // Reactivating the source here would make the new pin or HUD lose
        // its first key event. The next tool now owns the interaction.
        #[cfg(target_os = "macos")]
        if action.transfers_focus(self.config.record_delay) && self.capture_focus.take().is_some() {
            tracing::debug!(
                capture = self.capture_generation,
                "capture focus transferred to tool"
            );
        }
        match action {
            SessionAction::None => {}
            SessionAction::Redraw => {
                if let Some(s) = self.capture_sessions.get(&window_id) {
                    s.window.request_redraw();
                }
            }
            SessionAction::CloseAll => {
                self.close_all_capture_sessions();
                self.release_gpu_memory_if_idle();
            }
            SessionAction::PinDocument { monitor, doc } => {
                self.close_all_capture_sessions();
                self.spawn_pin_window(event_loop, monitor, *doc);
            }
            SessionAction::BeginRecording {
                monitor,
                region_local,
                format,
            } => {
                self.close_all_capture_sessions();
                self.schedule_capture(
                    event_loop,
                    countdown::Task::Recording(monitor, region_local, format),
                    self.config.record_delay,
                    Instant::now(),
                );
            }
            SessionAction::BeginScrollCapture {
                monitor,
                region_local,
            } => {
                self.close_all_capture_sessions();
                self.start_scroll_capture_session(event_loop, &monitor, region_local);
            }
            SessionAction::SaveAs {
                bytes,
                default_name,
                export,
            } => {
                // Temporarily hide capture overlays while NSSavePanel runs; restore them if
                // the user cancels or writing fails so annotations are never lost.
                self.set_capture_overlays_visible(false);
                if let Some(chosen) = choose_save_file_dialog(
                    Some(&self.config.save_directory),
                    &default_name,
                    export.format.allowed_extensions(),
                ) {
                    let final_path = ensure_screenshot_extension(&chosen, export.format);
                    match write_screenshot_bytes(&final_path, &bytes) {
                        Ok(()) => {
                            self.close_all_capture_sessions();
                            self.release_gpu_memory_if_idle();
                            if self.config.auto_save.enabled {
                                self.dispatch_auto_save_job(auto_save::AutoSaveJob {
                                    kind: schim_core::AutoSaveCaptureKind::Capture,
                                    payload: auto_save::AutoSavePayload::EncodedBytes(bytes),
                                    manual_save_dir: final_path.parent().map(|p| p.to_path_buf()),
                                    export,
                                });
                            }
                            let msg = i18n::fill(
                                i18n::t().capture_status_saved,
                                &[&pretty_display_path(&final_path)],
                            );
                            self.show_save_status(msg, false);
                        }
                        Err(e) => {
                            self.set_capture_overlays_visible(true);
                            let msg = i18n::fill(i18n::t().capture_status_save_failed, &[&e]);
                            self.show_save_status(msg, true);
                        }
                    }
                } else {
                    self.set_capture_overlays_visible(true);
                }
            }
            SessionAction::SaveAsFailed(err) => {
                let msg = i18n::fill(i18n::t().capture_status_save_failed, &[&err]);
                self.show_save_status(msg, true);
            }
        }
    }

    fn close_all_capture_sessions(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(focus) = self.capture_focus.take() {
            let owned = self.capture_sessions.values().any(|s| s.window.has_focus())
                || self
                    .pending_capture
                    .as_ref()
                    .is_some_and(|p| p.overlays.iter().any(|(_, w)| w.has_focus()));
            focus.restore(owned);
        }
        self.pending_capture = None;
        if let Some(filters) = &mut self.filters {
            for session in self.capture_sessions.values() {
                filters.release_layer(session.base_layer_id());
            }
        }
        self.capture_sessions.clear();
    }

    fn set_capture_overlays_visible(&self, visible: bool) {
        for session in self.capture_sessions.values() {
            session.window.set_visible(visible);
            if visible {
                let _ = configure_capture_overlay_window(&*session.window, None);
                session.window.request_redraw();
            }
        }
    }

    fn update_pin_menu(&self) {
        if let Some(tray) = &self.tray {
            tray.set_has_pins(!(self.pins.is_empty() && self.scroll_pins.is_empty()));
        }
    }

    fn close_pin(&mut self, window_id: WindowId) {
        if let Some(pin) = self.pins.remove(&window_id)
            && let Some(filters) = &mut self.filters
        {
            filters.release_layer(pin.base_layer_id());
        }
        self.update_pin_menu();
        self.release_gpu_memory_if_idle();
    }

    fn close_all_pins(&mut self) {
        if let Some(filters) = &mut self.filters {
            for pin in self.pins.values() {
                filters.release_layer(pin.base_layer_id());
            }
        }
        self.pins.clear();
        self.scroll_pins.clear();
        self.update_pin_menu();
        self.release_gpu_memory_if_idle();
    }

    fn expire_capture_cache(&mut self, now: Instant) {
        if self
            .capture_cache_expires
            .is_some_and(|deadline| now >= deadline)
        {
            self.capture_cache_expires = None;
            // A cancelled job can only populate its detached capturer.
            logging::capture_memory(self.capture_generation, "before_expiry");
            self.capturer = default_capturer().into();
            if self.gpu.is_none() {
                self.text_engine = None;
                release_free_heap_memory();
                logging::capture_memory(self.capture_generation, "after_expiry");
            }
            tracing::debug!("capture cache expired");
        }
    }

    /// Once the last Schim window is gone, drops the whole GPU context (device, queue,
    /// vello renderer, pipelines) and trims libmalloc's small-block caches, so the menu-bar
    /// daemon idles small. Metal's per-queue command-buffer pools only grow, so keeping the
    /// device alive pinned tens of MB after every capture. The next window rebuilds the
    /// context (`ensure_gpu`) in ~10 ms, warm from the system shader cache.
    fn release_gpu_memory_if_idle(&mut self) {
        let idle = self.pending_capture.is_none()
            && self.capture_sessions.is_empty()
            && (self.pins.is_empty() && self.scroll_pins.is_empty())
            && self.settings_win.is_none()
            && self.whats_new_win.is_none()
            && self.recording.is_none()
            && self.recording_done.is_none()
            && self.scroll_capture.is_none();
        if !idle || self.gpu.is_none() {
            return;
        }
        self.filters = None;
        self.gpu = None;
        if self.capture_cache_expires.is_some() {
            self.capture_cache_expires = Some(Instant::now() + CAPTURE_CACHE_IDLE);
        } else {
            self.text_engine = None;
        }
        GpuContext::release_global();
        let heap = release_free_heap_memory();
        tracing::debug!(bytes = heap, "returned cached heap memory to the OS");
    }

    /// Runs OCR off the main thread, in the `--ocr-worker` child process; the result comes
    /// back as [`AppUserEvent::OcrDone`].
    fn spawn_ocr(&self, request: ocr_job::OcrRequest) {
        let proxy = self.proxy.clone();
        let failure = request.start_failure("failed to start OCR thread".into());
        let spawned = ocr_job::spawn(request, ocr_worker::provider(), move |done| {
            let _ = proxy.send_event(AppUserEvent::OcrDone(Box::new(done)));
        });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "failed to start OCR thread");
            let _ = self
                .proxy
                .send_event(AppUserEvent::OcrDone(Box::new(failure)));
        }
    }

    fn on_ocr_done(&mut self, done: ocr_job::OcrDone) {
        #[cfg(windows)]
        if done.missing_language {
            components::prompt_ocr_language();
        }
        let window_id = done.target;
        if let Some(session) = self.capture_sessions.get_mut(&window_id) {
            match session.on_ocr_done(done) {
                SessionAction::CloseAll => {
                    self.close_all_capture_sessions();
                    self.release_gpu_memory_if_idle();
                }
                SessionAction::Redraw => session.window.request_redraw(),
                _ => {}
            }
        } else if let Some(pin) = self.pins.get_mut(&window_id) {
            if pin.on_ocr_done(done) == PinEventOutcome::Redraw {
                pin.window.request_redraw();
            }
        } else {
            tracing::debug!("dropped OCR result for a closed window");
        }
    }

    fn spawn_pin_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        monitor: schim_core::MonitorInfo,
        doc: SchimDocument,
    ) {
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::error!(error = %e, "GPU missing for pin");
                return;
            }
        };
        match PinWindow::create(
            event_loop,
            &gpu,
            monitor,
            doc,
            self.config.default_color,
            self.config.stroke_width,
            self.config.ocr_accuracy.is_accurate(),
            self.config.save_directory.clone(),
            self.config.screenshot_export_options(),
            self.config.auto_save.enabled,
            self.config.shortcuts.clone(),
        ) {
            Ok(pin) => {
                let wid = pin.window.id();
                self.pins.insert(wid, pin);
                self.update_pin_menu();
            }
            Err(e) => tracing::error!(error = %e, "failed to create PinWindow"),
        }
    }

    fn start_recording_session(
        &mut self,
        event_loop: &ActiveEventLoop,
        monitor: &schim_core::MonitorInfo,
        region_local: schim_core::LogicalRect,
        format: RecordingFormat,
    ) {
        if self.recording.is_some() {
            tracing::warn!("recording is already active");
            return;
        }
        self.recording_done = None;
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::error!(error = %e, "GPU missing for recording HUD");
                return;
            }
        };
        let proxy = self.proxy.clone();
        let prefs = RecordingPrefs {
            mp4: self.config.mp4,
            mp4_fps: self.config.mp4_fps,
            gif_fps: self.config.gif_fps,
            capture_system_audio: self.config.capture_system_audio,
            capture_microphone: self.config.capture_microphone,
        };
        match RecordingSession::start(
            event_loop,
            &gpu,
            monitor,
            Some(region_local),
            format,
            self.config.recording_directory.clone(),
            prefs,
            move || {
                let _ = proxy.send_event(AppUserEvent::TickRecordingHud);
            },
        ) {
            Ok(rec) => {
                self.recording = Some(rec);
                if let Some(tray) = &self.tray {
                    tray.set_recording(true, &self.config.shortcuts.global_record);
                }
            }
            Err(e) => {
                tracing::error!(error = %e, "failed to start recording");
                #[cfg(windows)]
                schim_pal::platform::show_warning_alert("Schim", &e.to_string());
            }
        }
    }

    fn spawn_output(
        &mut self,
        finish: impl FnOnce() -> Result<CaptureOutput, String> + Send + 'static,
    ) {
        self.spawn_output_with_notify(finish, false);
    }

    fn spawn_output_with_notify(
        &mut self,
        finish: impl FnOnce() -> Result<CaptureOutput, String> + Send + 'static,
        notify_save_status: bool,
    ) {
        self.latest_output += 1;
        self.pending_outputs += 1;
        let id = self.latest_output;
        let clipboard_version = default_clipboard().change_count();
        let proxy = self.proxy.clone();
        let job = move || {
            let output = finish();
            let _ = proxy.send_event(AppUserEvent::OutputReady {
                id,
                clipboard_version,
                notify_save_status,
                output,
            });
        };
        // Keep ownership until a worker exists. If the OS cannot start a thread,
        // finish synchronously so a requested save or recording is still finalized.
        let (tx, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        match std::thread::Builder::new()
            .name("schim-finish".into())
            .spawn(move || {
                if let Ok(job) = rx.recv() {
                    job();
                }
            }) {
            Ok(_) => {
                if let Err(e) = tx.send(Box::new(job)) {
                    (e.0)();
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, "finishing capture on the current thread");
                job();
            }
        }
    }

    fn show_save_status(&mut self, message: String, is_error: bool) {
        if is_error {
            tracing::error!(status = %message, "capture save failed");
        } else {
            tracing::info!(status = %message, "capture saved");
        }
        let duration = Duration::from_secs(if is_error { 5 } else { 3 });
        self.status_toast = PlatformStatusToast::show(&message, is_error)
            .ok()
            .map(|toast| (toast, Instant::now() + duration));
        if let Some(sw) = &mut self.settings_win {
            if is_error {
                sw.set_status(message, true);
            } else {
                sw.set_saved_status(message);
            }
        }
    }

    fn begin_shutdown(&mut self, action: Shutdown, event_loop: &ActiveEventLoop) {
        self.countdown = None;
        self.shutdown = Some(action);
        self.recording_done = None;
        self.stop_recording_session();
        self.cancel_scroll_capture_session();
        self.close_all_capture_sessions();
        self.close_all_pins();
        self.status_toast = None;
        self.settings_win = None;
        self.close_whats_new_window();
        self.config.save_best_effort();
        self.complete_shutdown(event_loop);
    }

    fn complete_shutdown(&mut self, event_loop: &ActiveEventLoop) {
        if self.pending_outputs != 0 {
            return;
        }
        let Some(action) = self.shutdown.take() else {
            return;
        };
        if let Shutdown::Restart = action {
            let result = std::env::current_exe().and_then(|exe| {
                let mut command = std::process::Command::new(exe);
                #[cfg(windows)]
                command.arg("--restart");
                command.arg("--settings").spawn()
            });
            if let Err(e) = result {
                tracing::error!(error = %e, "could not restart Schim");
                return;
            }
        }
        event_loop.exit();
    }

    fn stop_recording_session(&mut self) {
        if let Some(rec) = self.recording.take() {
            if let Some(tray) = &self.tray {
                tray.set_recording(false, &self.config.shortcuts.global_record);
            }
            self.spawn_output(rec.finish());
        }
        self.release_gpu_memory_if_idle();
    }

    fn show_recording_done_hud(
        &mut self,
        event_loop: &ActiveEventLoop,
        published: PublishedRecording,
    ) {
        let Some(anchor) = published.hud_anchor else {
            return;
        };
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::warn!(error = %e, "GPU missing for recording completion HUD");
                return;
            }
        };
        match RecordingDoneHud::open(
            event_loop,
            &gpu,
            published.path,
            published.format,
            published.state,
            anchor,
        ) {
            Ok(hud) => self.recording_done = Some(hud),
            Err(e) => tracing::warn!(error = %e, "could not open recording completion HUD"),
        }
    }

    fn dismiss_recording_done_hud(&mut self) {
        if self.recording_done.take().is_some() {
            self.release_gpu_memory_if_idle();
        }
    }

    fn start_scroll_capture_session(
        &mut self,
        event_loop: &ActiveEventLoop,
        monitor: &schim_core::MonitorInfo,
        region_local: schim_core::LogicalRect,
    ) {
        self.cancel_scroll_capture_session();
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::error!(error = %e, "GPU missing for scroll capture HUD");
                return;
            }
        };
        let proxy = self.proxy.clone();
        let prefs = ScrollCapturePrefs {
            rate_mode: self.config.scroll_capture_rate_mode,
            manual_speed: self.config.scroll_capture_speed,
            quality: self.config.scroll_capture_quality,
            screenshot_export: self.config.screenshot_export_options(),
        };
        match ScrollCaptureSession::start(
            event_loop,
            &gpu,
            monitor,
            region_local,
            self.config.save_directory.clone(),
            prefs,
            move || {
                let _ = proxy.send_event(AppUserEvent::TickScrollHud);
            },
        ) {
            Ok(session) => self.scroll_capture = Some(session),
            Err(e) => tracing::error!(error = %e, "failed to start scroll capture"),
        }
    }

    fn cancel_scroll_capture_session(&mut self) {
        self.scroll_capture = None;
        self.release_gpu_memory_if_idle();
    }

    fn should_run_auto_save_cleanup(&mut self) -> bool {
        if !self.config.auto_save.enabled
            || self.config.auto_save.cleanup_mode != schim_core::AutoSaveCleanupMode::Auto
            || self.config.auto_save.retention == schim_core::AutoSaveRetention::Forever
        {
            return false;
        }
        let due = self
            .last_auto_save_cleanup
            .is_none_or(|last| last.elapsed() >= auto_save::AUTO_CLEANUP_INTERVAL);
        if due {
            self.last_auto_save_cleanup = Some(Instant::now());
        }
        due
    }

    fn make_scroll_auto_save(&mut self) -> Option<ScrollAutoSave> {
        if !self.config.auto_save.enabled {
            return None;
        }
        let run_cleanup = self.should_run_auto_save_cleanup();
        let proxy = self.proxy.clone();
        Some(ScrollAutoSave {
            config: self.config.auto_save.clone(),
            run_cleanup,
            on_event: Box::new(move |ev| {
                let _ = proxy.send_event(AppUserEvent::AutoSaveFinished(Box::new(ev)));
            }),
        })
    }

    fn dispatch_auto_save_job(&mut self, job: auto_save::AutoSaveJob) {
        if !self.config.auto_save.enabled {
            return;
        }
        let run_cleanup = self.should_run_auto_save_cleanup();
        let proxy = self.proxy.clone();
        auto_save::spawn_auto_save(self.config.auto_save.clone(), job, run_cleanup, move |ev| {
            let _ = proxy.send_event(AppUserEvent::AutoSaveFinished(Box::new(ev)));
        });
    }

    fn on_auto_save_event(&mut self, ev: auto_save::AutoSaveEvent) {
        let t = i18n::t();
        match ev {
            auto_save::AutoSaveEvent::Saved {
                path,
                cleaned_files,
            } => {
                tracing::info!(
                    path = %path.display(),
                    cleaned_files,
                    "auto-saved screenshot"
                );
                if let Some(sw) = &mut self.settings_win {
                    sw.refresh_auto_save_summary();
                    sw.window.request_redraw();
                }
            }
            auto_save::AutoSaveEvent::SavedToFallback {
                configured_dir,
                fallback_path,
                reason,
            } => {
                tracing::warn!(
                    configured = %configured_dir.display(),
                    fallback = %fallback_path.display(),
                    error = %reason,
                    "auto-save directory unavailable; saved to fallback directory"
                );
                let msg = i18n::fill(
                    t.auto_save_fallback_notice,
                    &[
                        &pretty_display_path(&configured_dir),
                        &reason,
                        &pretty_display_path(&fallback_path),
                    ],
                );
                if let Some(sw) = &mut self.settings_win {
                    sw.refresh_auto_save_summary();
                    sw.set_status(msg, true);
                } else {
                    self.status_toast = PlatformStatusToast::show(&msg, true)
                        .ok()
                        .map(|toast| (toast, Instant::now() + Duration::from_secs(5)));
                }
            }
            auto_save::AutoSaveEvent::Failed {
                configured_dir,
                reason,
            } => {
                tracing::error!(
                    dir = %configured_dir.display(),
                    error = %reason,
                    "auto-save screenshot failed"
                );
                let msg = i18n::fill(
                    t.auto_save_failed_notice,
                    &[&pretty_display_path(&configured_dir), &reason],
                );
                if let Some(sw) = &mut self.settings_win {
                    sw.set_status(msg, true);
                } else {
                    self.status_toast = PlatformStatusToast::show(&msg, true)
                        .ok()
                        .map(|toast| (toast, Instant::now() + Duration::from_secs(5)));
                }
            }
            auto_save::AutoSaveEvent::StartupCleanupDone {
                deleted_files,
                freed_bytes,
                failed_files,
            } => {
                if deleted_files > 0 || failed_files > 0 {
                    tracing::info!(
                        deleted_files,
                        freed_bytes,
                        failed_files,
                        "startup auto-save cleanup finished"
                    );
                }
                if let Some(sw) = &mut self.settings_win {
                    sw.refresh_auto_save_summary();
                    sw.window.request_redraw();
                }
            }
        }
    }

    fn apply_config(
        &mut self,
        mut new_cfg: AppConfig,
        change: ConfigChange,
    ) -> (Vec<ShortcutSlot>, std::io::Result<()>) {
        new_cfg.sanitize();
        if !matches!(change, ConfigChange::Reload | ConfigChange::ServicesSaved) {
            new_cfg.storage_error |= self.config.storage_error;
            if let Err(err) = new_cfg.save() {
                if let Some(sw) = &mut self.settings_win {
                    sw.sync_from_app(
                        self.config.clone(),
                        self.hotkey_conflicts.clone(),
                        i18n::t().tr_save_failed.into(),
                        true,
                    );
                }
                return (self.hotkey_conflicts.clone(), Err(err));
            }
        }
        let old_lang = self.config.language;
        let appearance_changed = old_lang != new_cfg.language || self.config.theme != new_cfg.theme;
        let shortcuts_changed = self.config.shortcuts != new_cfg.shortcuts
            || matches!(
                change,
                ConfigChange::Undo
                    | ConfigChange::ResetAll
                    | ConfigChange::ResetPage(SettingsCategory::Shortcuts)
            );
        if self.config.menu_bar_click != new_cfg.menu_bar_click
            && let Some(tray) = &self.tray
        {
            tray.set_menu_bar_click(new_cfg.menu_bar_click);
        }
        if let Some(tray) = &self.tray {
            tray.set_capture_cursor(new_cfg.show_capture_cursor);
        }
        if self.config.window_snap != new_cfg.window_snap {
            tracing::info!(
                window_snap = new_cfg.window_snap,
                "capture preferences changed"
            );
        }
        self.config = new_cfg;
        schim_pal::platform::network::set_proxy(&self.config.network_proxy);
        translate::set_config(&self.config.translation);
        self.config.apply_language();
        logging::apply_config(
            &self.config.logging,
            matches!(change, ConfigChange::Edit | ConfigChange::Reload),
        );
        let saved = Ok(());

        let conflicts = if shortcuts_changed {
            if let Some(hk) = &mut self.hotkeys {
                hk.reload(&self.config.shortcuts)
            } else {
                Vec::new()
            }
        } else {
            self.hotkey_conflicts.clone()
        };
        self.hotkey_conflicts = conflicts.clone();

        if (shortcuts_changed || old_lang != self.config.language)
            && let Some(tray) = &self.tray
        {
            tray.update_shortcuts(&self.config.shortcuts);
        }
        if let Some(wn) = &mut self.whats_new_win {
            wn.sync_appearance(self.config.theme);
            if old_lang != self.config.language {
                self.fetch_whats_new_notes();
            }
        }
        if appearance_changed {
            for window in [
                self.recording.as_ref().map(|s| &s.window),
                self.recording_done.as_ref().map(|s| &s.window),
                self.scroll_capture.as_ref().map(|s| &s.window),
            ]
            .into_iter()
            .flatten()
            {
                window.request_redraw();
            }
        }
        let export_opts = self.config.screenshot_export_options();
        for session in self.capture_sessions.values_mut() {
            if appearance_changed || shortcuts_changed {
                session.refresh_controls();
            }
            session.set_runtime_prefs(
                self.config.color_format,
                self.config.ocr_accuracy.is_accurate(),
                self.config.save_directory.clone(),
                export_opts,
                self.config.auto_save.enabled,
                self.config.shortcuts.clone(),
            );
        }
        for pin in self.pins.values_mut() {
            if appearance_changed || shortcuts_changed {
                pin.refresh_controls();
            }
            pin.set_runtime_prefs(
                self.config.ocr_accuracy.is_accurate(),
                self.config.save_directory.clone(),
                export_opts,
                self.config.auto_save.enabled,
                self.config.shortcuts.clone(),
            );
        }
        (conflicts, saved)
    }

    fn open_or_focus_whats_new_window(&mut self, event_loop: &ActiveEventLoop) {
        let Some((prev_ver, updated_ver)) = self.post_update_record.as_ref().and_then(|r| {
            r.parsed_range()?;
            Some((r.previous_version.clone(), r.updated_version.clone()))
        }) else {
            return;
        };
        if let Some(win) = &mut self.whats_new_win {
            win.focus();
            self.fetch_whats_new_notes();
            return;
        }
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::error!(error = %e, "GPU missing for What's New window");
                return;
            }
        };
        match WhatsNewWindow::create(event_loop, &gpu, self.config.theme, prev_ver, updated_ver) {
            Ok(win) => {
                self.whats_new_win = Some(win);
                if let Some(record) = self.post_update_record.as_mut()
                    && let Err(e) = updater::mark_notes_shown(
                        record,
                        &schim_pal::paths::post_update_record_path(),
                    )
                {
                    tracing::warn!(error = %e, "failed to persist What's New shown flag");
                }
                self.fetch_whats_new_notes();
            }
            Err(e) => tracing::error!(error = %e, "failed to create WhatsNewWindow"),
        }
    }

    fn fetch_whats_new_notes(&mut self) {
        let Some(record) = self.post_update_record.as_ref() else {
            return;
        };
        let Some((prev, updated)) = record.parsed_range() else {
            return;
        };
        if let Some(win) = &mut self.whats_new_win {
            win.set_loading();
        }
        let proxy = self.proxy.clone();
        let locale = i18n::locale();
        // A retry, reopen or language change supersedes any in-flight response.
        self.notes_request_id += 1;
        if let Err(e) = updater::spawn_fetch_release_notes(
            self.notes_request_id,
            prev,
            updated,
            locale,
            move |ev| {
                let _ = proxy.send_event(AppUserEvent::Update(Box::new(ev)));
            },
        ) {
            tracing::error!(error = %e, "failed to spawn release notes fetch thread");
            if let Some(win) = &mut self.whats_new_win {
                win.set_failed(i18n::t().transfer_failed.into());
            }
        }
    }

    fn close_whats_new_window(&mut self) {
        if self.whats_new_win.take().is_some() {
            if let Some(settings) = &self.settings_win {
                settings.focus();
            }
            self.release_gpu_memory_if_idle();
        }
    }

    fn open_or_focus_settings_window(&mut self, event_loop: &ActiveEventLoop) {
        self.ensure_settings_window(event_loop);
        // Both windows become key on creation. Only show notes once settings is ready.
        if should_show_notes_after_settings(
            self.settings_win.is_some(),
            self.post_update_record.as_ref(),
        ) {
            self.open_or_focus_whats_new_window(event_loop);
        }
    }

    fn ensure_settings_window(&mut self, event_loop: &ActiveEventLoop) {
        self.components.probe_on_demand();
        if let Some(win) = &self.settings_win {
            win.focus();
            return;
        }
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::error!(error = %e, "GPU missing for settings window");
                return;
            }
        };
        match SettingsWindow::create(
            event_loop,
            &gpu,
            self.config.clone(),
            self.boot_config,
            self.app_version.clone(),
            self.update_status.clone(),
            self.hotkey_conflicts.clone(),
        ) {
            Ok(win) => {
                self.settings_win = Some(win);
                tracing::info!("opened settings window");
            }
            Err(e) => tracing::error!(error = %e, "failed to create SettingsWindow"),
        }
    }

    fn reload_config_from_disk(&mut self) {
        match AppConfig::load_strict() {
            Ok(new_cfg) => {
                let (conflicts, _) = self.apply_config(new_cfg, ConfigChange::Reload);
                let t = i18n::t();
                let (msg, is_err) = if conflicts.is_empty() {
                    (t.config_reloaded.to_string(), false)
                } else {
                    (t.config_reloaded_with_conflicts.to_string(), true)
                };
                if let Some(sw) = &mut self.settings_win {
                    sw.refresh_title();
                    sw.sync_from_app(self.config.clone(), conflicts, msg, is_err);
                }
                tracing::info!("reloaded Schim config.toml cleanly");
            }
            Err(err) => {
                tracing::warn!(error = %err, "failed to reload config.toml");
                if let Some(sw) = &mut self.settings_win {
                    sw.sync_from_app(
                        self.config.clone(),
                        self.hotkey_conflicts.clone(),
                        err,
                        true,
                    );
                }
            }
        }
    }

    fn set_update_status(&mut self, status: UpdateStatus) {
        self.update_status = status.clone();
        if let Some(sw) = &mut self.settings_win {
            sw.set_update_status(status);
        }
    }

    fn start_update_check(&mut self, silent: bool, delay: Option<Duration>) {
        if self.update_status.is_busy() {
            return;
        }
        if !silent {
            self.set_update_status(UpdateStatus::Checking);
        }
        let proxy = self.proxy.clone();
        let include_pre = self.config.include_prereleases;
        let spawned = updater::spawn_check(include_pre, silent, delay, move |ev| {
            let _ = proxy.send_event(AppUserEvent::Update(Box::new(ev)));
        });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "failed to start update check thread");
            if !silent {
                self.set_update_status(UpdateStatus::Failed {
                    message: e.to_string(),
                    release_url: Some(GITHUB_RELEASES_PAGE_URL.to_string()),
                });
            }
        }
    }

    fn start_update_install(&mut self) {
        let Some(update) = self.update_status.available().cloned() else {
            return;
        };
        if !updater::can_auto_install(&update) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = Some(Arc::clone(&cancel));
        self.set_update_status(UpdateStatus::Downloading {
            version: update.version.clone(),
            downloaded_bytes: 0,
            total_bytes: update.dmg_size,
        });
        let proxy = self.proxy.clone();
        let spawned = updater::spawn_install(update, cancel, move |ev| {
            let _ = proxy.send_event(AppUserEvent::Update(Box::new(ev)));
        });
        if let Err(e) = spawned {
            self.update_cancel = None;
            tracing::error!(error = %e, "failed to start update installer thread");
            self.set_update_status(UpdateStatus::Failed {
                message: e.to_string(),
                release_url: Some(GITHUB_RELEASES_PAGE_URL.to_string()),
            });
        }
    }

    fn cancel_update_install(&mut self) {
        if let Some(flag) = &self.update_cancel {
            flag.store(true, Ordering::Relaxed);
        }
    }

    fn on_update_event(&mut self, event_loop: &ActiveEventLoop, ev: updater::UpdateEvent) {
        let is_installing = matches!(
            self.update_status,
            UpdateStatus::Downloading { .. }
                | UpdateStatus::Verifying { .. }
                | UpdateStatus::Installing { .. }
        );
        match ev {
            updater::UpdateEvent::CheckUpToDate {
                silent,
                latest_version,
            } => {
                if is_installing {
                    return;
                }
                if let Some(tray) = &mut self.tray {
                    tray.set_update_available(None);
                }
                self.set_update_status(UpdateStatus::UpToDate { latest_version });
                if !silent && let Some(sw) = &mut self.settings_win {
                    sw.set_status(i18n::t().update_status_uptodate.to_string(), false);
                }
            }
            updater::UpdateEvent::CheckAvailable { silent, update } => {
                if is_installing {
                    return;
                }
                let ver = update.version.clone();
                if let Some(tray) = &mut self.tray {
                    tray.set_update_available(Some(&ver));
                }
                let notice = update_available_notice(&update, silent);
                self.set_update_status(UpdateStatus::Available(update));
                if let Some(message) = notice
                    && let Some(sw) = &mut self.settings_win
                {
                    sw.set_status(message, false);
                }
            }
            updater::UpdateEvent::CheckFailed { silent, message } => {
                if is_installing {
                    return;
                }
                if !silent {
                    self.set_update_status(UpdateStatus::Failed {
                        message: message.clone(),
                        release_url: Some(GITHUB_RELEASES_PAGE_URL.to_string()),
                    });
                    if let Some(sw) = &mut self.settings_win {
                        sw.set_status(
                            i18n::fill(i18n::t().pref_update_failed_desc, &[&message]),
                            true,
                        );
                    }
                }
            }
            updater::UpdateEvent::DownloadProgress {
                version,
                downloaded_bytes,
                total_bytes,
            } => {
                self.set_update_status(UpdateStatus::Downloading {
                    version,
                    downloaded_bytes,
                    total_bytes,
                });
            }
            updater::UpdateEvent::Verifying { version } => {
                self.set_update_status(UpdateStatus::Verifying { version });
            }
            updater::UpdateEvent::Installing { version } => {
                self.set_update_status(UpdateStatus::Installing { version });
            }
            updater::UpdateEvent::Cancelled { update } => {
                self.update_cancel = None;
                self.set_update_status(UpdateStatus::Available(update));
                if let Some(sw) = &mut self.settings_win {
                    sw.set_status(i18n::t().update_status_cancelled.to_string(), false);
                }
            }
            updater::UpdateEvent::InstallFailed {
                message,
                release_url,
            } => {
                self.update_cancel = None;
                self.set_update_status(UpdateStatus::Failed {
                    message: message.clone(),
                    release_url,
                });
                if let Some(sw) = &mut self.settings_win {
                    sw.set_status(
                        i18n::fill(i18n::t().pref_update_failed_desc, &[&message]),
                        true,
                    );
                }
            }
            updater::UpdateEvent::InstalledReadyToRestart {
                version,
                app_bundle,
            } => {
                self.update_cancel = None;
                self.config.save_best_effort();
                if let Err(err) = updater::schedule_relaunch_app(&app_bundle) {
                    tracing::error!(error = %err, "failed to schedule relaunch after update");
                    self.set_update_status(UpdateStatus::Failed {
                        message: err,
                        release_url: Some(GITHUB_RELEASES_PAGE_URL.to_string()),
                    });
                    return;
                }
                if let Some(sw) = &mut self.settings_win {
                    sw.set_status(
                        i18n::fill(i18n::t().update_status_restarting, &[&version]),
                        false,
                    );
                }
                self.stop_recording_session();
                self.close_all_capture_sessions();
                self.pins.clear();
                self.scroll_pins.clear();
                self.settings_win = None;
                self.whats_new_win = None;
                event_loop.exit();
            }
            updater::UpdateEvent::ReleaseNotes { request_id, result } => {
                if request_id == self.notes_request_id
                    && let Some(wn) = &mut self.whats_new_win
                {
                    match result {
                        Ok(notes) => wn.set_loaded(notes),
                        Err(message) => {
                            tracing::warn!(request_id, "could not load post-update release notes");
                            wn.set_failed(message);
                        }
                    }
                }
            }
        }
    }

    fn target_dir_ref(&self, target: DirectoryTarget) -> &std::path::Path {
        match target {
            DirectoryTarget::SaveScreenshot => &self.config.save_directory,
            DirectoryTarget::SaveRecording => &self.config.recording_directory,
            DirectoryTarget::LogDir => &self.config.logging.directory,
            DirectoryTarget::AutoSaveDir => &self.config.auto_save.directory,
        }
    }

    fn set_target_dir(&mut self, target: DirectoryTarget, path: std::path::PathBuf) {
        match target {
            DirectoryTarget::SaveScreenshot => self.config.save_directory = path,
            DirectoryTarget::SaveRecording => self.config.recording_directory = path,
            DirectoryTarget::LogDir => self.config.logging.directory = path,
            DirectoryTarget::AutoSaveDir => self.config.auto_save.directory = path,
        }
    }
}

fn should_show_notes_after_settings(
    settings_ready: bool,
    record: Option<&PostUpdateRecord>,
) -> bool {
    settings_ready
        && record
            .is_some_and(|r| !r.shown && r.should_auto_show(&updater::current_runtime_version()))
}

fn startup_actions(capture: bool, settings: bool) -> impl Iterator<Item = SystemAction> {
    [
        capture.then_some(SystemAction::StartCapture),
        settings.then_some(SystemAction::OpenShortcutSettings),
    ]
    .into_iter()
    .flatten()
}

fn update_available_notice(update: &AvailableUpdate, silent: bool) -> Option<String> {
    if silent {
        return None;
    }
    let t = i18n::t();
    Some(
        if update.manual.is_some() || !updater::can_auto_install(update) {
            i18n::fill(t.update_status_manual_available, &[&update.version])
        } else {
            i18n::fill(t.update_status_available, &[&update.version])
        },
    )
}

fn open_release_page(
    silent: bool,
    url: &str,
    open: impl FnOnce(&str) -> bool,
) -> Result<(), String> {
    if silent {
        return Ok(());
    }
    if open(url) {
        Ok(())
    } else {
        Err(i18n::fill(
            i18n::t().update_err_open_browser_failed,
            &[&url],
        ))
    }
}

impl ApplicationHandler<AppUserEvent> for SchimApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.tray.is_none() {
            let p = self.proxy.clone();
            match PlatformStatusBar::new(&self.config.shortcuts, move |act| {
                let _ = p.send_event(AppUserEvent::Action(act, Instant::now()));
            }) {
                Ok(tray) => {
                    tray.set_menu_bar_click(self.config.menu_bar_click);
                    tray.set_capture_cursor(self.config.show_capture_cursor);
                    self.tray = Some(tray)
                }
                Err(e) => tracing::error!(error = %e, "failed to create menubar tray"),
            }
        }

        if self.hotkeys.is_none() {
            let p = self.proxy.clone();
            match PlatformGlobalHotkeys::register_with_config(&self.config.shortcuts, move |act| {
                let started = Instant::now();
                if matches!(
                    act,
                    SystemAction::StartCapture
                        | SystemAction::StartOcrCapture
                        | SystemAction::StartTranslation
                        | SystemAction::StartRecording
                ) {
                    tracing::debug!(action = ?act, "capture hotkey received");
                }
                let _ = p.send_event(AppUserEvent::Action(act, started));
            }) {
                Ok((hk, conflicts)) => {
                    self.hotkey_conflicts = conflicts;
                    self.hotkeys = Some(hk);
                }
                Err(e) => tracing::error!(error = %e, "failed to register global hotkeys"),
            }
        }

        for action in startup_actions(
            std::mem::take(&mut self.immediate_capture),
            std::mem::take(&mut self.open_settings_on_start),
        ) {
            self.user_event(event_loop, AppUserEvent::Action(action, Instant::now()));
        }

        if !self.startup_auto_save_cleaned {
            self.startup_auto_save_cleaned = true;
            if self.config.auto_save.enabled
                && self.config.auto_save.cleanup_mode == schim_core::AutoSaveCleanupMode::Auto
                && self.config.auto_save.retention != schim_core::AutoSaveRetention::Forever
            {
                self.last_auto_save_cleanup = Some(Instant::now());
                let proxy = self.proxy.clone();
                auto_save::spawn_startup_cleanup(self.config.auto_save.clone(), move |ev| {
                    let _ = proxy.send_event(AppUserEvent::AutoSaveFinished(Box::new(ev)));
                });
            }
        }

        if !self.startup_update_checked {
            self.startup_update_checked = true;
            if let Some(min_interval) = self.config.update_check_frequency.min_interval_secs() {
                let now_secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let due = match self.config.last_update_check_epoch_secs {
                    None => true,
                    Some(last) => now_secs.saturating_sub(last) >= min_interval,
                };
                if due {
                    self.config.last_update_check_epoch_secs = Some(now_secs);
                    self.config.save_best_effort();
                    self.start_update_check(true, Some(Duration::from_secs(3)));
                }
            }
        }
    }

    /// Wakes the loop when a hovered toolbar button's tooltip is due, and otherwise
    /// sleeps until the next event: hovering never turns into a redraw loop.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let timer_wake = self.tick_countdown(event_loop, now);
        self.expire_capture_cache(now);
        let mut next_wake = self.capture_cache_expires;
        if let Some(at) = timer_wake {
            next_wake = Some(next_wake.map_or(at, |n| n.min(at)));
        }
        let mut handle = |poll: TooltipPoll, window: &Window| match poll {
            TooltipPoll::Idle => {}
            TooltipPoll::Show => window.request_redraw(),
            TooltipPoll::At(at) => next_wake = Some(next_wake.map_or(at, |n| n.min(at))),
        };
        for session in self.capture_sessions.values_mut() {
            handle(session.poll_tooltip(now), &session.window);
            if let Some(at) = session.next_retry {
                if now >= at {
                    session.next_retry = None;
                    session.window.request_redraw();
                } else {
                    handle(TooltipPoll::At(at), &session.window);
                }
            }
        }
        for pin in self.pins.values_mut() {
            handle(pin.poll_tooltip(now), &pin.window);
        }
        if let Some(snapshot) = &mut self.reset_snapshot
            && snapshot.config.is_some()
        {
            if now >= snapshot.expires {
                snapshot.config = None;
                if let Some(sw) = &self.settings_win {
                    sw.window.request_redraw();
                }
            } else {
                next_wake = Some(next_wake.map_or(snapshot.expires, |n| n.min(snapshot.expires)));
            }
        }
        if let Some(sw) = &mut self.settings_win {
            let (wake, outcome) = sw.poll_middle(now);
            if let Some(at) = wake {
                next_wake = Some(next_wake.map_or(at, |n| n.min(at)));
            }
            self.handle_settings_outcome(event_loop, outcome);
        }
        if let Some(sw) = &mut self.settings_win
            && let Some(at) = sw.poll_saved_status(now)
        {
            next_wake = Some(next_wake.map_or(at, |n| n.min(at)));
        }
        if let Some((_, expires)) = &self.status_toast {
            if now >= *expires {
                self.status_toast = None;
            } else {
                next_wake = Some(next_wake.map_or(*expires, |n| n.min(*expires)));
            }
        }
        if let Some(done) = &self.recording_done {
            match done.poll_dismiss(now) {
                Ok(Some(at)) => next_wake = Some(next_wake.map_or(at, |n| n.min(at))),
                Ok(None) => {}
                Err(()) => self.dismiss_recording_done_hud(),
            }
        }
        for pin in self.scroll_pins.values_mut() {
            if let Some(at) = pin.poll_retry(now) {
                next_wake = Some(next_wake.map_or(at, |n| n.min(at)));
            }
        }
        self.compress_next_pin();
        event_loop.set_control_flow(match next_wake {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppUserEvent) {
        match event {
            AppUserEvent::OutputReady {
                id,
                clipboard_version,
                notify_save_status,
                output,
            } => {
                self.pending_outputs -= 1;
                match output {
                    Ok(output) => {
                        let saved_as_path = match &output {
                            CaptureOutput::SavedAs(path) => Some(path.clone()),
                            _ => None,
                        };
                        match output.publish(
                            default_clipboard().as_ref(),
                            id == self.latest_output,
                            clipboard_version,
                            self.config.copy_recording_to_clipboard,
                        ) {
                            Ok(Some(published)) if self.shutdown.is_none() => {
                                self.show_recording_done_hud(event_loop, published);
                            }
                            Ok(_) => {}
                            Err(e) => {
                                tracing::error!(error = %e, "could not copy finished capture");
                            }
                        }
                        if notify_save_status && let Some(path) = saved_as_path {
                            if self
                                .scroll_capture
                                .as_ref()
                                .is_some_and(ScrollCaptureSession::is_frozen)
                            {
                                self.scroll_capture = None;
                                self.release_gpu_memory_if_idle();
                            }
                            let msg = i18n::fill(
                                i18n::t().capture_status_saved,
                                &[&pretty_display_path(&path)],
                            );
                            self.show_save_status(msg, false);
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "could not finish capture");
                        if notify_save_status {
                            if let Some(sc) = self.scroll_capture.as_ref()
                                && sc.is_frozen()
                            {
                                sc.restore_after_save_as();
                            }
                            let msg = i18n::fill(i18n::t().capture_status_save_failed, &[&e]);
                            self.show_save_status(msg, true);
                        }
                    }
                }
                self.complete_shutdown(event_loop);
            }
            _ if self.shutdown.is_some() => {}
            AppUserEvent::Preview(id, sent, frame) => {
                if let Some(pending) = self.pending_capture.as_mut().filter(|p| p.id == id)
                    && let Some((_, window)) =
                        pending.overlays.iter().find(|(m, _)| m.id == frame.display)
                {
                    let trace = schim_pal::CaptureTrace {
                        id,
                        started: pending.started,
                    };
                    let start = trace.elapsed_us();
                    let queue = sent.elapsed().as_micros();
                    match schim_pal::platform::FreezeLayer::show(&**window, &frame) {
                        Ok(layer) => {
                            window.set_cursor(winit::window::CursorIcon::Crosshair);
                            pending.previews.insert(window.id(), layer);
                            let done = trace.elapsed_us();
                            tracing::info!(
                                capture = id,
                                display = frame.display.0,
                                priority = pending.priority == Some(frame.display),
                                callback_at_us = frame.callback_us,
                                event_queue_us = queue,
                                layer_us = done - start,
                                elapsed_us = done,
                                "capture freeze submitted"
                            );
                            logging::capture_memory(id, "preview");
                        }
                        Err(e) => {
                            tracing::warn!(capture=id,display=frame.display.0,error=%e,"capture preview unavailable")
                        }
                    }
                }
            }
            AppUserEvent::Captured(id, sent, result) => {
                self.finish_capture(event_loop, id, sent, result)
            }
            AppUserEvent::PinCompressed {
                window,
                source,
                store,
            } => {
                self.compressing_pin = false;
                if let Some(store) = store
                    && let Some(pin) = self.pins.get_mut(&window)
                    && pin
                        .doc
                        .base_frame
                        .active_frame()
                        .is_some_and(|f| source.as_ptr() == Arc::as_ptr(f))
                {
                    pin.doc.base_frame = store;
                }
            }
            AppUserEvent::OcrDone(done) => self.on_ocr_done(*done),
            AppUserEvent::Update(ev) => self.on_update_event(event_loop, *ev),
            AppUserEvent::Component(ev) => {
                let notice = self.components.apply_event(*ev);
                if let Some(sw) = &mut self.settings_win {
                    if let Some((msg, is_err)) = notice {
                        sw.set_status(msg, is_err);
                    } else {
                        sw.window.request_redraw();
                    }
                }
            }
            AppUserEvent::AutoSaveFinished(ev) => self.on_auto_save_event(*ev),
            AppUserEvent::TickRecordingHud => {
                if let Some(rec) = &self.recording {
                    rec.frame.refresh();
                    rec.window.request_redraw();
                }
            }
            AppUserEvent::TickScrollHud => {
                if let Some(sc) = &self.scroll_capture {
                    sc.window.request_redraw();
                }
            }
            #[cfg(target_os = "macos")]
            AppUserEvent::Action(SystemAction::CaptureStartup(id, action), _) => {
                use schim_pal::CaptureStartup;
                if self.capture_generation as u32 != id {
                    return;
                }
                tracing::debug!(
                    capture = id,
                    ?action,
                    pending = self.pending_capture.is_some(),
                    "capture startup command"
                );
                if let Some(pending) = &mut self.pending_capture {
                    match action {
                        CaptureStartup::Cancel => self.cancel_pending_capture(),
                        CaptureStartup::Confirm if pending.can_confirm() => {
                            pending.input.push(BufferedInput::Confirm)
                        }
                        CaptureStartup::Confirm => {}
                        CaptureStartup::ForegroundChanged => {
                            if pending.overlays.iter().any(|(_, w)| w.has_focus()) {
                                pending.startup_keys = None;
                            } else if self
                                .capture_focus
                                .as_ref()
                                .is_some_and(|f| !f.source_is_frontmost())
                            {
                                self.cancel_pending_capture();
                            }
                        }
                    }
                } else if self.capture_sessions.values().any(|s| s.window.has_focus()) {
                    // The worker can finish while the main thread is draining
                    // a Carbon command. It still belongs to this same snapshot.
                    match action {
                        CaptureStartup::Cancel => {
                            self.close_all_capture_sessions();
                            self.release_gpu_memory_if_idle();
                        }
                        CaptureStartup::Confirm => self.confirm_capture_preview(event_loop),
                        CaptureStartup::ForegroundChanged => {}
                    }
                }
            }
            AppUserEvent::Action(SystemAction::StartCapture, started) => {
                tracing::info!("starting area capture");
                if self.pending_capture.is_none() && self.capture_sessions.is_empty() {
                    self.schedule_capture(
                        event_loop,
                        countdown::Task::Screenshot,
                        self.config.capture_delay,
                        started,
                    );
                }
            }
            AppUserEvent::Action(SystemAction::StartTranslation, started) => {
                self.start_capture_session(event_loop, CaptureIntent::Translate, started);
            }
            AppUserEvent::Action(SystemAction::StartOcrCapture, started) => {
                tracing::info!("starting quick OCR capture");
                self.start_capture_session(event_loop, CaptureIntent::QuickOcr, started);
            }
            AppUserEvent::Action(SystemAction::StartRecording, started) => {
                if self.recording.is_some() {
                    self.stop_recording_session();
                } else if !self.cancel_countdown() {
                    let format = match self.config.default_recording_format {
                        RecordingFormatPref::Mp4 => RecordingFormat::Mp4,
                        RecordingFormatPref::Gif => RecordingFormat::Gif,
                    };
                    tracing::info!(?format, "starting area screen recording");
                    self.start_capture_session(
                        event_loop,
                        CaptureIntent::StartRecording(format),
                        started,
                    );
                }
            }
            AppUserEvent::Action(SystemAction::StopRecording, _) => {
                self.cancel_countdown();
                self.stop_recording_session();
            }
            AppUserEvent::Action(SystemAction::UnlockAllPins, _) => {
                for pin in self.pins.values_mut() {
                    pin.set_mouse_passthrough(false);
                }
            }
            AppUserEvent::Action(SystemAction::ToggleCaptureCursor, _) => {
                let mut next_cfg = self.config.clone();
                next_cfg.show_capture_cursor = !next_cfg.show_capture_cursor;
                let enabled = next_cfg.show_capture_cursor;
                let (conflicts, saved) = self.apply_config(next_cfg, ConfigChange::Edit);
                let msg = if enabled {
                    i18n::t().status_capture_cursor_on
                } else {
                    i18n::t().status_capture_cursor_off
                };
                tracing::info!(
                    show_capture_cursor = enabled,
                    "toggled screenshot mouse cursor"
                );
                if let Some(sw) = &mut self.settings_win {
                    sw.sync_from_app(self.config.clone(), conflicts, msg.to_string(), false);
                    sw.show_save_result(saved);
                }
                match PlatformStatusToast::show(msg, false) {
                    Ok(toast) => {
                        self.status_toast =
                            Some((toast, Instant::now() + Duration::from_millis(1600)));
                    }
                    Err(e) => tracing::debug!(error = %e, "could not display cursor toggle toast"),
                }
            }
            AppUserEvent::Action(SystemAction::CloseAllPins, _) => {
                self.close_all_pins();
            }
            AppUserEvent::Action(SystemAction::OpenShortcutSettings, _) => {
                self.open_or_focus_settings_window(event_loop);
            }
            AppUserEvent::Action(SystemAction::ReloadConfig, _) => {
                // The tray must honor the same draft guard as the Settings button.
                let action = self.settings_win.as_mut().map_or(
                    SettingsOutcome::ReloadRequested,
                    SettingsWindow::request_reload,
                );
                self.handle_settings_outcome(event_loop, action);
            }
            AppUserEvent::Action(SystemAction::OpenPreferencesHint, _) => {
                if !has_screen_capture_permission() {
                    open_screen_recording_settings();
                } else {
                    tracing::info!(
                        capture = %self.config.shortcuts.global_capture.display_platform(),
                        ocr = %self.config.shortcuts.global_ocr.display_platform(),
                        record = %self.config.shortcuts.global_record.display_platform(),
                        "Screen Recording permission granted"
                    );
                }
            }
            AppUserEvent::Action(SystemAction::CheckForUpdates, _) => {
                self.open_or_focus_settings_window(event_loop);
                if let Some(sw) = &mut self.settings_win {
                    sw.select_updates();
                }
                if !self.update_status.is_busy() && self.update_status.available().is_none() {
                    self.start_update_check(false, None);
                }
            }
            AppUserEvent::Action(SystemAction::Quit, _) => {
                let action = self.settings_win.as_mut().map_or(
                    SettingsOutcome::QuitAppRequested,
                    SettingsWindow::request_quit,
                );
                self.handle_settings_outcome(event_loop, action);
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if let Some(pending) = &mut self.pending_capture
            && pending.overlays.iter().any(|(_, w)| w.id() == window_id)
        {
            if matches!(event, WindowEvent::CloseRequested)
                || matches!(&event, WindowEvent::KeyboardInput { event, .. }
                    if event.state.is_pressed() && event.logical_key == winit::keyboard::NamedKey::Escape)
            {
                self.cancel_pending_capture();
            } else {
                if let WindowEvent::MouseInput { state, .. } = &event {
                    tracing::debug!(
                        capture = pending.id,
                        us = pending.started.elapsed().as_micros(),
                        ?state,
                        "capture buffered mouse button"
                    );
                }
                pending.buffer(window_id, event);
            }
            return;
        }

        let Some(gpu) = self.gpu.as_ref().map(Arc::clone) else {
            return;
        };

        // 1. Recording HUD events
        if self
            .recording
            .as_ref()
            .is_some_and(|r| r.window.id() == window_id)
        {
            let outcome = if let Some(rec) = self.recording.as_mut() {
                match event {
                    WindowEvent::RedrawRequested => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        rec.render(&gpu, te, self.config.theme);
                        RecordingHudOutcome::None
                    }
                    WindowEvent::ThemeChanged(theme) => {
                        rec.on_theme_changed(theme);
                        RecordingHudOutcome::None
                    }
                    WindowEvent::Resized(sz) => {
                        rec.resize(&gpu, sz.width, sz.height);
                        rec.window.request_redraw();
                        RecordingHudOutcome::None
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        rec.on_cursor_moved(position.x, position.y);
                        RecordingHudOutcome::None
                    }
                    WindowEvent::CursorLeft { .. } => {
                        rec.on_cursor_left();
                        RecordingHudOutcome::None
                    }
                    WindowEvent::MouseInput { state, button, .. } => {
                        rec.on_mouse_input(state, button)
                    }
                    WindowEvent::CloseRequested => RecordingHudOutcome::StopRecording,
                    _ => RecordingHudOutcome::None,
                }
            } else {
                RecordingHudOutcome::None
            };
            match outcome {
                RecordingHudOutcome::None => {}
                RecordingHudOutcome::Redraw => {
                    if let Some(r) = &self.recording {
                        r.window.request_redraw();
                    }
                }
                RecordingHudOutcome::StopRecording => self.stop_recording_session(),
            }
            return;
        }

        // 1a. Post-recording completion HUD events
        if self
            .recording_done
            .as_ref()
            .is_some_and(|h| h.window.id() == window_id)
        {
            let outcome = if let Some(done) = self.recording_done.as_mut() {
                match event {
                    WindowEvent::RedrawRequested => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        done.render(&gpu, te, self.config.theme);
                        RecordingDoneOutcome::None
                    }
                    WindowEvent::ThemeChanged(theme) => {
                        done.on_theme_changed(theme);
                        RecordingDoneOutcome::None
                    }
                    WindowEvent::Resized(sz) => {
                        done.resize(&gpu, sz.width, sz.height);
                        done.window.request_redraw();
                        RecordingDoneOutcome::None
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        done.on_cursor_moved(position.x, position.y)
                    }
                    WindowEvent::CursorLeft { .. } => done.on_cursor_left(),
                    WindowEvent::MouseInput { state, button, .. } => {
                        done.on_mouse_input(state, button)
                    }
                    WindowEvent::KeyboardInput { event, .. } => done.on_key_input(&event),
                    WindowEvent::CloseRequested => RecordingDoneOutcome::Dismiss,
                    _ => RecordingDoneOutcome::None,
                }
            } else {
                RecordingDoneOutcome::None
            };
            match outcome {
                RecordingDoneOutcome::None => {}
                RecordingDoneOutcome::Redraw => {
                    if let Some(done) = &self.recording_done {
                        done.window.request_redraw();
                    }
                }
                RecordingDoneOutcome::Dismiss => self.dismiss_recording_done_hud(),
            }
            return;
        }

        if let Some(pin) = self.scroll_pins.get_mut(&window_id) {
            if pin.handle(&gpu, event) {
                self.scroll_pins.remove(&window_id);
                self.update_pin_menu();
                self.release_gpu_memory_if_idle();
            }
            return;
        }

        // 1a. Scrolling ("long") screenshot HUD events
        if self
            .scroll_capture
            .as_ref()
            .is_some_and(|s| s.window.id() == window_id)
        {
            let outcome = if let Some(sc) = self.scroll_capture.as_mut() {
                match event {
                    WindowEvent::RedrawRequested => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        sc.render(&gpu, te, self.config.theme);
                        ScrollHudOutcome::None
                    }
                    WindowEvent::ThemeChanged(theme) => {
                        sc.on_theme_changed(theme);
                        ScrollHudOutcome::None
                    }
                    WindowEvent::Resized(sz) => {
                        sc.resize(&gpu, sz.width, sz.height);
                        sc.window.request_redraw();
                        ScrollHudOutcome::None
                    }
                    WindowEvent::ModifiersChanged(mods) => {
                        sc.set_modifiers(mods.state());
                        ScrollHudOutcome::None
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        sc.on_cursor_moved(position.x, position.y);
                        ScrollHudOutcome::None
                    }
                    WindowEvent::CursorLeft { .. } => {
                        sc.on_cursor_left();
                        ScrollHudOutcome::None
                    }
                    WindowEvent::MouseInput { state, button, .. } => {
                        sc.on_mouse_input(state, button)
                    }
                    WindowEvent::KeyboardInput { event, .. } => sc.on_key_input(&event),
                    WindowEvent::CloseRequested => ScrollHudOutcome::Cancel,
                    _ => ScrollHudOutcome::None,
                }
            } else {
                ScrollHudOutcome::None
            };
            match outcome {
                ScrollHudOutcome::None => {}
                ScrollHudOutcome::Pin => {
                    if let Some(sc) = self.scroll_capture.as_mut() {
                        match sc.pin(event_loop, &gpu) {
                            Ok(pin) => {
                                self.scroll_pins.insert(pin.window.id(), pin);
                                self.scroll_capture = None;
                                self.update_pin_menu();
                            }
                            Err(e) => {
                                if sc.is_frozen() {
                                    self.scroll_capture = None;
                                    self.release_gpu_memory_if_idle();
                                }
                                self.show_save_status(e, true);
                            }
                        }
                    }
                }
                ScrollHudOutcome::FinishSave | ScrollHudOutcome::FinishCopy => {
                    if let Some(sc) = self.scroll_capture.take() {
                        let auto_save = self.make_scroll_auto_save();
                        self.spawn_output(
                            sc.finish(outcome == ScrollHudOutcome::FinishSave, auto_save),
                        );
                    }
                    self.release_gpu_memory_if_idle();
                }
                ScrollHudOutcome::FinishSaveAs => {
                    let prepared = self
                        .scroll_capture
                        .as_mut()
                        .map(ScrollCaptureSession::prepare_save_as);
                    match prepared {
                        Some(Ok(pending)) => {
                            if let Some(chosen) = choose_save_file_dialog(
                                Some(&self.config.save_directory),
                                pending.default_name(),
                                pending.format().allowed_extensions(),
                            ) {
                                let auto_save = self.make_scroll_auto_save();
                                self.spawn_output_with_notify(
                                    pending.finish_to_path(chosen, auto_save),
                                    true,
                                );
                            } else if let Some(sc) = self.scroll_capture.as_ref() {
                                // User cancelled Save As: restore frozen HUD so stitched content
                                // is preserved for Save, Copy, or another Save As attempt.
                                sc.restore_after_save_as();
                            }
                        }
                        Some(Err(err)) => {
                            let msg = i18n::fill(i18n::t().capture_status_save_failed, &[&err]);
                            self.show_save_status(msg, true);
                        }
                        None => self.release_gpu_memory_if_idle(),
                    }
                }
                ScrollHudOutcome::Cancel => self.cancel_scroll_capture_session(),
            }
            return;
        }

        // 1b. What's New window events
        if self
            .whats_new_win
            .as_ref()
            .is_some_and(|w| w.window.id() == window_id)
        {
            let outcome = if let Some(wn) = self.whats_new_win.as_mut() {
                match event {
                    WindowEvent::RedrawRequested => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        wn.render(&gpu, te);
                        WhatsNewOutcome::None
                    }
                    WindowEvent::Resized(sz) => {
                        wn.resize(&gpu, sz.width, sz.height);
                        wn.window.request_redraw();
                        WhatsNewOutcome::None
                    }
                    WindowEvent::ThemeChanged(_) | WindowEvent::Occluded(false) => {
                        WhatsNewOutcome::Redraw
                    }
                    WindowEvent::ModifiersChanged(mods) => {
                        wn.set_modifiers(mods.state());
                        WhatsNewOutcome::None
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        wn.on_cursor_moved(position.x, position.y)
                    }
                    WindowEvent::MouseWheel { delta, .. } => wn.on_mouse_wheel(delta),
                    WindowEvent::MouseInput { state, button, .. } => {
                        wn.on_mouse_input(state, button)
                    }
                    WindowEvent::KeyboardInput { event, .. } => wn.on_key_input(&event),
                    WindowEvent::CloseRequested => WhatsNewOutcome::CloseWindow,
                    _ => WhatsNewOutcome::None,
                }
            } else {
                WhatsNewOutcome::None
            };
            match outcome {
                WhatsNewOutcome::None => {}
                WhatsNewOutcome::Redraw => {
                    if let Some(wn) = &self.whats_new_win {
                        wn.window.request_redraw();
                    }
                }
                WhatsNewOutcome::RetryRequested => {
                    self.fetch_whats_new_notes();
                }
                WhatsNewOutcome::OpenGitHubRequested => {
                    if let Err(message) =
                        open_release_page(false, GITHUB_RELEASES_PAGE_URL, open_url_in_browser)
                        && let Some(sw) = &mut self.settings_win
                    {
                        sw.set_status(message, true);
                    }
                }
                WhatsNewOutcome::CloseWindow => {
                    self.close_whats_new_window();
                }
            }
            return;
        }

        // 1c. Settings window events
        if self
            .settings_win
            .as_ref()
            .is_some_and(|s| s.window.id() == window_id)
        {
            let outcome = if let Some(sw) = self.settings_win.as_mut() {
                match event {
                    WindowEvent::RedrawRequested => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        let update_notes_range = self.post_update_record.as_ref().and_then(|r| {
                            r.parsed_range()?;
                            Some((r.previous_version.as_str(), r.updated_version.as_str()))
                        });
                        let comp_views = self.components.snapshots();
                        sw.render(
                            &gpu,
                            te,
                            self.filters.as_ref(),
                            self.reset_snapshot
                                .as_ref()
                                .map(|s| (s.page, Instant::now() < s.expires)),
                            update_notes_range,
                            &comp_views,
                        );
                        SettingsOutcome::None
                    }
                    WindowEvent::Resized(sz) => {
                        sw.resize(&gpu, sz.width, sz.height);
                        sw.window.request_redraw();
                        SettingsOutcome::None
                    }
                    WindowEvent::Focused(false) => sw.cancel_recording(),
                    WindowEvent::Focused(true) => {
                        sw.refresh_logs_if_needed();
                        SettingsOutcome::None
                    }
                    WindowEvent::ThemeChanged(theme) => sw.on_theme_changed(theme),
                    WindowEvent::ModifiersChanged(mods) => {
                        sw.set_modifiers(mods.state());
                        SettingsOutcome::None
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        sw.on_cursor_moved(position.x, position.y)
                    }
                    WindowEvent::MouseWheel { delta, .. } => sw.on_mouse_wheel(delta),
                    WindowEvent::MouseInput { state, button, .. } => {
                        sw.on_mouse_input(state, button)
                    }
                    WindowEvent::Ime(ime) => sw.on_ime(ime),
                    WindowEvent::KeyboardInput { event, .. } => sw.on_key_input(&event),
                    // The first frame can be skipped while the new window is still occluded;
                    // redraw once it becomes visible or the window stays blank.
                    WindowEvent::Occluded(false) => SettingsOutcome::Redraw,
                    WindowEvent::CloseRequested => sw.request_close(),
                    _ => SettingsOutcome::None,
                }
            } else {
                SettingsOutcome::None
            };
            self.handle_settings_outcome(event_loop, outcome);
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        // 2. Capture overlay events
        if self.capture_sessions.contains_key(&window_id) {
            let window_id = if matches!(&event, WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && !event.repeat && event.logical_key == winit::keyboard::NamedKey::Enter)
            {
                CaptureSession::enter_target(&self.capture_sessions, window_id)
            } else {
                window_id
            };
            // All displays share one Quick OCR selection. Keep rendering and allow cancellation.
            if self.capture_sessions.values().any(|s| s.quick_ocr_busy())
                && matches!(
                    &event,
                    WindowEvent::MouseInput { .. }
                        | WindowEvent::MouseWheel { .. }
                        | WindowEvent::KeyboardInput { .. }
                )
            {
                if matches!(&event,WindowEvent::KeyboardInput{event,..} if event.state.is_pressed() && event.logical_key==winit::keyboard::NamedKey::Escape)
                {
                    self.close_all_capture_sessions();
                    self.release_gpu_memory_if_idle();
                }
                return;
            }
            let mut action = SessionAction::None;
            if let Some(session) = self.capture_sessions.get_mut(&window_id) {
                match event {
                    WindowEvent::RedrawRequested => {
                        session.render(&gpu, filters, &mut self.text_engine, self.config.theme);
                    }
                    WindowEvent::ThemeChanged(theme) => {
                        session.on_theme_changed(theme);
                    }
                    WindowEvent::Resized(size) => {
                        session.resize(&gpu, size.width, size.height);
                        session.window.request_redraw();
                    }
                    WindowEvent::ModifiersChanged(mods) => {
                        session.set_modifiers(mods.state());
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        action = session.on_cursor_moved(position.x, position.y);
                    }
                    WindowEvent::CursorLeft { .. } => action = session.on_cursor_left(),
                    WindowEvent::MouseWheel { delta, phase, .. } => {
                        action = session.on_mouse_wheel(delta, phase);
                    }
                    WindowEvent::MouseInput { state, button, .. } => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        action = session.on_mouse_input(state, button, &gpu, filters, te);
                    }
                    WindowEvent::KeyboardInput { event, .. } => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        action = session.on_key_input(&event, &gpu, filters, te);
                    }
                    WindowEvent::CloseRequested => {
                        action = SessionAction::CloseAll;
                    }
                    _ => {}
                }
            }
            self.apply_capture_action(event_loop, window_id, action);
            return;
        }

        // 3. Pin window events
        if self.pins.contains_key(&window_id) {
            let mut outcome = PinEventOutcome::None;
            let mut pending_auto_save = None;
            if let Some(pin) = self.pins.get_mut(&window_id) {
                match event {
                    WindowEvent::RedrawRequested => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        pin.render(&gpu, filters, te, self.config.theme);
                    }
                    WindowEvent::ThemeChanged(theme) => {
                        pin.on_theme_changed(theme);
                    }
                    WindowEvent::Resized(size) => {
                        pin.resize_surface(&gpu, size.width, size.height);
                        pin.window.request_redraw();
                    }
                    WindowEvent::Focused(false) => pin.focus_lost(),
                    WindowEvent::ModifiersChanged(mods) => {
                        pin.set_modifiers(mods.state());
                    }
                    WindowEvent::CursorEntered { .. } => {
                        outcome = pin.set_hovered(true);
                    }
                    WindowEvent::CursorLeft { .. } => {
                        outcome = pin.set_hovered(false);
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        outcome = pin.on_cursor_moved(position.x, position.y);
                    }
                    WindowEvent::MouseWheel { delta, .. } => {
                        outcome = pin.on_mouse_wheel(delta);
                    }
                    WindowEvent::MouseInput { state, button, .. } => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        outcome = pin.on_mouse_input(state, button, &gpu, filters, te);
                    }
                    WindowEvent::KeyboardInput { event, .. } => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        outcome = pin.on_key_input(&event, &gpu, filters, te);
                    }
                    WindowEvent::CloseRequested => {
                        outcome = PinEventOutcome::CloseSelf;
                    }
                    _ => {}
                }
                pending_auto_save = pin.take_auto_save_job();
                if let Some(request) = pin.take_ocr_request() {
                    self.spawn_ocr(request);
                }
            }
            if let Some(job) = pending_auto_save {
                self.dispatch_auto_save_job(job);
            }

            match outcome {
                PinEventOutcome::None => {}
                PinEventOutcome::Redraw => {
                    if let Some(p) = self.pins.get(&window_id) {
                        p.window.request_redraw();
                    }
                }
                PinEventOutcome::CloseSelf => {
                    self.close_pin(window_id);
                }
            }
        }
    }
}

/// Non-interactive diagnostic verification invoked via `schim-app --self-test`.
fn run_self_test() -> Result<(), String> {
    let gpu = GpuContext::global().map_err(|e| e.to_string())?;
    let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
    let mut text_engine = TextEngine::new();

    let capturer = default_capturer();
    let topology = capturer.displays().map_err(|e| e.to_string())?;
    let windows = capturer.window_hierarchy().map_err(|e| e.to_string())?;
    let has_tcc = has_screen_capture_permission();

    let (capture_source, test_frame) = if has_tcc {
        match capturer.capture_displays(&topology) {
            Ok(mut frames) if !frames.is_empty() => {
                ("native screen capture (live)", frames.remove(0).frame)
            }
            _ => (
                "synthetic-fallback",
                RgbaFrame::synthetic_diagnostic(640, 400, 2.0),
            ),
        }
    } else {
        (
            "synthetic (TCC Screen Recording ungranted in CLI)",
            RgbaFrame::synthetic_diagnostic(640, 400, 2.0),
        )
    };

    // 1. Verify Pin handoff, QOI+LZ4 compression, secondary re-edit, Undo/Redo, and 1:1 PNG export
    let crop_w = test_frame.width.min(480);
    let crop_h = test_frame.height.min(320);
    let mut doc = SchimDocument::new(
        1,
        Arc::clone(&test_frame),
        PhysicalRect::new(0, 0, crop_w, crop_h),
    );
    let rect_id = doc.add_node(AnnotationNode::Rect {
        id: 0,
        bounds: RectF::new(16.0, 16.0, 120.0, 80.0),
        style: StrokeFillStyle {
            stroke_color: ColorRgba::RED,
            stroke_width: 3.0,
            fill_color: None,
        },
        radius: 6.0,
    });
    doc.add_node(AnnotationNode::Arrow {
        id: 0,
        start: PointF::new(20.0, 110.0),
        end: PointF::new(140.0, 110.0),
        ctrl: None,
        style: ArrowStyle {
            color: ColorRgba::GREEN,
            stroke_width: 3.0,
            head_size: 12.0,
        },
    });
    doc.add_node(AnnotationNode::Mosaic {
        id: 0,
        region: FilterRegion::Rect(RectF::new(150.0, 16.0, 60.0, 60.0)),
        block_size: 8,
    });
    doc.add_node(AnnotationNode::Blur {
        id: 0,
        region: FilterRegion::Rect(RectF::new(150.0, 84.0, 60.0, 40.0)),
        sigma: 6.0,
    });

    // Simulate Pin dormant compression -> wake up for secondary re-edit -> mutate historical node
    let compressed_bytes = doc.compress_base_frame().map_err(|e| e.to_string())?;
    doc.ensure_base_frame().map_err(|e| e.to_string())?;
    doc.selected_node = Some(rect_id);
    doc.set_selected_color(ColorRgba::BLUE);
    doc.add_node(AnnotationNode::StepCounter {
        id: 0,
        center: PointF::new(180.0, 150.0),
        index: 0,
        radius: 14.0,
        color: ColorRgba::ORANGE,
    });
    assert!(doc.undo());
    assert!(doc.redo());
    let png_bytes = export_document_png(&gpu, &mut filters, &mut text_engine, &mut doc, None)
        .map_err(|e| e.to_string())?;

    // 2. End-to-end macOS Vision OCR verification using GPU-rendered text frame
    let ocr_bg = Arc::new(
        schim_core::RgbaFrame::new(560, 160, 2.0, vec![255; 560 * 160 * 4])
            .map_err(|e| e.to_string())?,
    );
    let mut ocr_test_doc = SchimDocument::new(2, ocr_bg, PhysicalRect::new(0, 0, 560, 160));
    ocr_test_doc.add_node(AnnotationNode::Text {
        id: 0,
        origin: PointF::new(24.0, 24.0),
        content: "Schim OCR 2026".into(),
        font: TextStyle {
            font_size: 26.0,
            color: ColorRgba::BLACK,
            ..Default::default()
        },
        box_width: None,
    });
    let rendered_ocr_frame = export_document_rgba(
        &gpu,
        &mut filters,
        &mut text_engine,
        &mut ocr_test_doc,
        None,
    )
    .map_err(|e| e.to_string())?;
    // Same path as the app: Vision runs in a `--ocr-worker` child process.
    let ocr_doc = ocr_worker::provider()
        .recognize(&rendered_ocr_frame, &OcrHints::default())
        .map_err(|e| e.to_string())?;
    let ocr_text = ocr_doc.merged_text();
    if !ocr_text.contains("Schim") || !ocr_text.contains("2026") {
        return Err(format!("Vision OCR self-test mismatch: got {ocr_text:?}"));
    }
    let (live_sel, live_rects) =
        ocr_doc.extract_selection(PointF::new(20.0, 20.0), PointF::new(250.0, 70.0));
    if live_sel.is_empty() || live_rects.is_empty() {
        return Err("Live-Text selection returned empty result".into());
    }

    // 3. Verify GIF encoder probe
    let mut gif_buf = Vec::new();
    {
        let mut gif = GifEncoder::new(
            &mut gif_buf,
            GifConfig {
                width: 8,
                height: 8,
                default_delay_cs: 5,
                quant_sample_factor: 1,
                repeat_count: 0,
            },
        )
        .map_err(|e| e.to_string())?;
        gif.write_rgba_frame(&[255, 0, 0, 255].repeat(64), None)
            .map_err(|e| e.to_string())?;
        gif.write_rgba_frame(&[0, 255, 0, 255].repeat(64), None)
            .map_err(|e| e.to_string())?;
    }

    // 4. Verify ShortcutConfig parser, conflict validator, and AppConfig TOML round-trip
    let mut sc_cfg = AppConfig::default();
    let f2 = "F2".parse().map_err(|e| format!("{e}"))?;
    let opt_p = "Alt+P".parse().map_err(|e| format!("{e}"))?;
    sc_cfg
        .shortcuts
        .try_set(ShortcutSlot::GlobalCapture, f2)
        .map_err(|e| e.to_string())?;
    sc_cfg
        .shortcuts
        .try_set(ShortcutSlot::LocalPassthrough, opt_p)
        .map_err(|e| e.to_string())?;
    if !matches!(
        sc_cfg.shortcuts.try_set(ShortcutSlot::GlobalOcr, f2),
        Err(ShortcutError::Conflict { .. })
    ) {
        return Err("ShortcutConfig conflict check failed".into());
    }
    let toml_text = toml::to_string_pretty(&sc_cfg).map_err(|e| e.to_string())?;
    let roundtrip: AppConfig = toml::from_str(&toml_text).map_err(|e| e.to_string())?;
    if roundtrip.shortcuts != sc_cfg.shortcuts {
        return Err("AppConfig ShortcutConfig TOML roundtrip mismatch".into());
    }

    let primary = topology.primary_monitor();
    println!(
        "Schim self-test OK:\n  adapter: {}\n  displays: {} (primary: {})\n  visible_windows: {}\n  capture_path: {}\n  pin_reedit_png_bytes: {}\n  qoi_lz4_compressed_bytes: {}\n  vision_ocr_text: {:?} (live_rects: {})\n  gif_probe_bytes: {}\n  custom_shortcuts: ok ({} configurable slots)",
        gpu.adapter_name(),
        topology.monitors.len(),
        primary
            .map(|m| format!(
                "{}x{} @{}x",
                m.physical_size.width, m.physical_size.height, m.scale_factor
            ))
            .unwrap_or_else(|| "none".into()),
        windows.len(),
        capture_source,
        png_bytes.len(),
        compressed_bytes,
        ocr_text,
        live_rects.len(),
        gif_buf.len(),
        ShortcutSlot::ALL.len()
    );
    Ok(())
}

#[cfg(test)]
mod capture_start_tests {
    use super::*;
    use winit::event::{DeviceId, ElementState, MouseButton};

    fn pending() -> PendingCapture {
        PendingCapture {
            id: 2,
            started: Instant::now(),
            intent: CaptureIntent::Standard,
            priority: None,
            pointer: None,
            previews: HashMap::new(),
            overlays: Vec::new(),
            input: Vec::new(),
            #[cfg(target_os = "macos")]
            startup_keys: None,
        }
    }

    #[test]
    fn early_drag_preserves_press_and_release_coordinates() {
        let mut capture = pending();
        let id = WindowId::dummy();
        let position = |x| WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: winit::dpi::PhysicalPosition::new(x, 50.0),
        };
        let button = |state| WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        };
        capture.buffer(id, position(1.0));
        capture.buffer(id, position(10.0));
        capture.buffer(id, button(ElementState::Pressed));
        capture.buffer(id, position(20.0));
        capture.buffer(id, WindowEvent::RedrawRequested);
        capture.buffer(id, position(90.0));
        capture.buffer(id, button(ElementState::Released));
        assert_eq!(
            capture.input,
            vec![
                BufferedInput::Window(id, position(10.0)),
                BufferedInput::Window(id, button(ElementState::Pressed)),
                BufferedInput::Window(id, position(90.0)),
                BufferedInput::Window(id, button(ElementState::Released)),
            ]
        );
    }

    #[test]
    fn early_motion_stays_on_its_display() {
        let mut capture = pending();
        for i in [1, 2] {
            capture.buffer(
                WindowId::from(i),
                WindowEvent::CursorMoved {
                    device_id: DeviceId::dummy(),
                    position: winit::dpi::PhysicalPosition::new(1.0, 2.0),
                },
            );
        }
        assert_eq!(capture.input.len(), 2);
    }

    #[test]
    fn early_manual_press_blocks_window_confirmation() {
        let mut capture = pending();
        capture.buffer(
            WindowId::dummy(),
            WindowEvent::MouseInput {
                device_id: DeviceId::dummy(),
                state: ElementState::Pressed,
                button: MouseButton::Left,
            },
        );
        assert!(!capture.can_confirm());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_immediate_tool_handoffs_keep_keyboard_focus() {
        let region_local = schim_core::LogicalRect::new(0., 0., 60., 40.);
        let monitor = schim_core::MonitorInfo {
            id: schim_core::DisplayId(1),
            name: String::new(),
            logical_rect: region_local,
            physical_size: schim_core::PhysicalSize::new(120, 80),
            scale_factor: 2.,
            is_primary: true,
        };
        let pin = SessionAction::PinDocument {
            monitor: monitor.clone(),
            doc: Box::new(SchimDocument::new(
                1,
                RgbaFrame::synthetic_diagnostic(120, 80, 2.),
                PhysicalRect::new(0, 0, 120, 80),
            )),
        };
        let scroll = SessionAction::BeginScrollCapture {
            monitor: monitor.clone(),
            region_local,
        };
        let recording = SessionAction::BeginRecording {
            monitor,
            region_local,
            format: RecordingFormat::Mp4,
        };
        assert!(pin.transfers_focus(3));
        assert!(scroll.transfers_focus(3));
        assert!(recording.transfers_focus(0));
        assert!(!recording.transfers_focus(3));
        assert!(!SessionAction::CloseAll.transfers_focus(0));
        assert!(!SessionAction::Redraw.transfers_focus(0));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn early_return_preserves_cursor_order_and_only_confirms_once() {
        let mut capture = pending();
        let position = |x| WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: winit::dpi::PhysicalPosition::new(x, 50.0),
        };
        let id = WindowId::dummy();
        capture.buffer(id, position(1.0));
        assert!(capture.can_confirm());
        capture.input.push(BufferedInput::Confirm);
        capture.buffer(id, position(2.0));
        assert!(!capture.can_confirm());
        assert_eq!(
            capture.input,
            vec![
                BufferedInput::Window(id, position(1.0)),
                BufferedInput::Confirm,
                BufferedInput::Window(id, position(2.0)),
            ]
        );
    }
}

#[cfg(test)]
mod output_tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Clipboard {
        raw: Mutex<Vec<u8>>,
        file_urls: Mutex<Vec<std::path::PathBuf>>,
        fail_file_url: bool,
    }

    impl schim_pal::ClipboardProvider for Clipboard {
        fn change_count(&self) -> Option<isize> {
            Some(2)
        }
        fn read_text(&self) -> Option<String> {
            None
        }
        fn copy_text(&self, text: &str) -> Result<(), PalError> {
            self.copy_png_bytes(text.as_bytes())
        }
        fn copy_file_url(&self, path: &std::path::Path) -> Result<(), PalError> {
            if self.fail_file_url {
                return Err(PalError::ClipboardFailed("simulated error".into()));
            }
            self.file_urls.lock().unwrap().push(path.to_path_buf());
            Ok(())
        }
        fn copy_png_bytes(&self, bytes: &[u8]) -> Result<(), PalError> {
            *self.raw.lock().unwrap() = bytes.to_vec();
            Ok(())
        }
        fn copy_rgba_frame(&self, _: &RgbaFrame) -> Result<(), PalError> {
            unreachable!()
        }
    }

    #[test]
    fn delayed_exports_respect_newer_jobs_and_clipboard_changes() {
        let clipboard = Clipboard::default();
        CaptureOutput::Png(vec![1])
            .publish(&clipboard, true, Some(2), true)
            .unwrap();
        CaptureOutput::File("stale".into())
            .publish(&clipboard, false, Some(2), true)
            .unwrap();
        CaptureOutput::Png(vec![3])
            .publish(&clipboard, true, Some(1), true)
            .unwrap();
        assert_eq!(*clipboard.raw.lock().unwrap(), [1]);
        CaptureOutput::File("saved".into())
            .publish(&clipboard, true, Some(2), true)
            .unwrap();
        assert_eq!(*clipboard.raw.lock().unwrap(), b"saved");
        // Save As leaves the clipboard untouched so existing clipboard contents are preserved.
        CaptureOutput::SavedAs("custom.png".into())
            .publish(&clipboard, true, Some(2), true)
            .unwrap();
        assert_eq!(*clipboard.raw.lock().unwrap(), b"saved");
    }

    #[test]
    fn recording_output_copies_file_url_only_when_enabled_and_clipboard_unchanged() {
        use schim_core::recording::RecordingClipboardState;

        let clipboard = Clipboard::default();
        let path = std::path::PathBuf::from("/tmp/Schim_demo.mp4");

        // Disabled setting: saves without touching clipboard.
        let res = CaptureOutput::Recording {
            path: path.clone(),
            format: RecordingFormat::Mp4,
            hud_anchor: None,
        }
        .publish(&clipboard, true, Some(2), false)
        .unwrap()
        .unwrap();
        assert_eq!(res.state, RecordingClipboardState::Saved);
        assert!(clipboard.file_urls.lock().unwrap().is_empty());

        // Clipboard changed during finalization: does not overwrite.
        let res = CaptureOutput::Recording {
            path: path.clone(),
            format: RecordingFormat::Mp4,
            hud_anchor: None,
        }
        .publish(&clipboard, true, Some(1), true)
        .unwrap()
        .unwrap();
        assert_eq!(res.state, RecordingClipboardState::CopySkipped);
        assert!(clipboard.file_urls.lock().unwrap().is_empty());

        let older = CaptureOutput::Recording {
            path: path.clone(),
            format: RecordingFormat::Mp4,
            hud_anchor: None,
        }
        .publish(&clipboard, false, Some(2), true)
        .unwrap()
        .unwrap();
        assert_eq!(older.state, RecordingClipboardState::CopySkipped);
        assert!(clipboard.file_urls.lock().unwrap().is_empty());

        // Enabled and clipboard unchanged: writes file URL (not raw text).
        let res = CaptureOutput::Recording {
            path: path.clone(),
            format: RecordingFormat::Mp4,
            hud_anchor: None,
        }
        .publish(&clipboard, true, Some(2), true)
        .unwrap()
        .unwrap();
        assert_eq!(res.state, RecordingClipboardState::SavedAndCopied);
        assert_eq!(*clipboard.file_urls.lock().unwrap(), vec![path.clone()]);
        assert!(clipboard.raw.lock().unwrap().is_empty());

        // Copy error degrades to CopyFailed while still returning the saved path for retry.
        let failing = Clipboard {
            fail_file_url: true,
            ..Default::default()
        };
        let res = CaptureOutput::Recording {
            path: path.clone(),
            format: RecordingFormat::Gif,
            hud_anchor: None,
        }
        .publish(&failing, true, Some(2), true)
        .unwrap()
        .unwrap();
        assert_eq!(res.state, RecordingClipboardState::CopyFailed);
        assert_eq!(res.path, path);
    }
}

#[test]
fn startup_only_dispatches_explicit_requests() {
    use SystemAction::{OpenShortcutSettings, StartCapture};
    assert!(startup_actions(false, false).next().is_none());
    assert_eq!(
        startup_actions(false, true).collect::<Vec<_>>(),
        [OpenShortcutSettings]
    );
    assert_eq!(
        startup_actions(true, false).collect::<Vec<_>>(),
        [StartCapture]
    );
    assert_eq!(
        startup_actions(true, true).collect::<Vec<_>>(),
        [StartCapture, OpenShortcutSettings]
    );
}

#[test]
fn settings_must_be_ready_and_only_the_first_open_shows_notes() {
    let running = updater::current_runtime_version();
    let mut record =
        PostUpdateRecord::new_pending(&schim_core::AppVersion::parse("0.0.1").unwrap(), &running);
    assert!(!should_show_notes_after_settings(false, Some(&record)));
    assert!(!should_show_notes_after_settings(true, None));
    assert!(should_show_notes_after_settings(true, Some(&record)));
    record.mark_shown();
    assert!(!should_show_notes_after_settings(true, Some(&record)));
    assert!(
        record.parsed_range().is_some(),
        "manual reopening remains available"
    );
}

#[test]
fn silent_update_check_does_not_open_browser_and_reports_manual_policy() {
    let update = AvailableUpdate {
        version: "1.2.3".into(),
        tag_name: "v1.2.3".into(),
        html_url: "https://github.com/JeanAulis/Schim/releases/tag/v1.2.3".into(),
        prerelease: false,
        manual: Some(schim_core::ManualDownload {
            arch: Some("x64"),
            setup: true,
            zip: true,
            sums: true,
        }),
        dmg_name: None,
        dmg_url: None,
        dmg_size: 0,
        sha256sums_url: None,
        asset_digest_sha256: None,
    };
    assert!(!updater::can_auto_install(&update));
    assert_eq!(update_available_notice(&update, true), None);
    let notice = update_available_notice(&update, false).expect("non-silent manual notice");
    assert!(notice.contains("1.2.3"));
    assert!(notice.contains("手动") || notice.contains("manual"));
    assert!(!notice.contains("自动安装") && !notice.contains("Update Now"));

    let silent_opened = std::cell::Cell::new(false);
    assert!(
        open_release_page(true, &update.html_url, |_| {
            silent_opened.set(true);
            false
        })
        .is_ok()
    );
    assert!(!silent_opened.get());

    let opened = std::cell::Cell::new(false);
    assert!(
        open_release_page(false, &update.html_url, |url| {
            opened.set(true);
            assert_eq!(url, update.html_url.as_str());
            true
        })
        .is_ok()
    );
    assert!(opened.get());

    let attempted = std::cell::Cell::new(false);
    let err = open_release_page(false, GITHUB_RELEASES_PAGE_URL, |url| {
        attempted.set(true);
        assert_eq!(url, GITHUB_RELEASES_PAGE_URL);
        false
    })
    .expect_err("browser failure must surface");
    assert!(attempted.get());
    assert!(err.contains(GITHUB_RELEASES_PAGE_URL));
}
