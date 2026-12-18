//! Schim macOS menubar agent: instant capture, non-destructive pins, Vision OCR, and recording.

mod auto_save;
mod capture_session;
mod components;
mod config;
mod editor_helpers;
mod hover_tooltip;
#[cfg(target_os = "macos")]
mod large_alloc;
mod logging;
mod ocr_job;
mod ocr_worker;
mod pin_window;
mod recording_session;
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
    AnnotationNode, ArrowStyle, ColorRgba, ComponentRegistry, FilterRegion,
    GITHUB_RELEASES_PAGE_URL, PhysicalRect, PointF, PostUpdateRecord, RecordingFormatPref, RectF,
    RgbaFrame, SchimDocument, SettingsCategory, ShortcutError, ShortcutSlot, StrokeFillStyle,
    TextStyle, UpdateStatus, ensure_screenshot_extension, i18n, write_screenshot_bytes,
};
use schim_gif::{GifConfig, GifEncoder};
use schim_pal::paths::pretty_display_path;
use schim_pal::platform::{
    PlatformGlobalHotkeys, PlatformStatusBar, PlatformStatusToast, choose_directory_dialog,
    choose_save_file_dialog, configure_capture_overlay_window, default_capturer, default_clipboard,
    has_screen_capture_permission, open_file_in_default_app, open_screen_recording_settings,
    open_url_in_browser, release_free_heap_memory,
};
use schim_pal::{
    CaptureOptions, OcrHints, OcrProvider, PalError, RecordingFormat, ScreenCapturer, SystemAction,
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
    Action(SystemAction),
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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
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

    let immediate_capture = args.iter().any(|a| a == "--capture");
    let open_settings_on_start = args.iter().any(|a| a == "--settings");
    let config = AppConfig::load_or_default();
    logging::init(&config.logging);
    set_preferred_gpu_power(config.gpu_power_preference);
    config.apply_language();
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

struct SchimApp {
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
    capturer: Box<dyn ScreenCapturer>,
    capture_sessions: HashMap<WindowId, CaptureSession>,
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
            capturer: default_capturer(),
            capture_sessions: HashMap::new(),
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

    fn start_capture_session(&mut self, event_loop: &ActiveEventLoop, intent: CaptureIntent) {
        if !self.capture_sessions.is_empty() {
            return;
        }
        self.recording_done = None;
        let started = Instant::now();
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::error!(error = %e, "failed to initialize GPU context");
                return;
            }
        };

        let topology = match self.capturer.displays() {
            Ok(t) => t,
            Err(e) => {
                tracing::error!(error = %e, "failed to enumerate displays");
                return;
            }
        };
        let windows = self.capturer.window_hierarchy().unwrap_or_default();

        let capture_options = CaptureOptions {
            show_cursor: matches!(intent, CaptureIntent::Standard)
                && self.config.show_capture_cursor,
        };
        let captured = match self
            .capturer
            .capture_displays_with_options(&topology, capture_options)
        {
            Ok(frames) => frames,
            Err(PalError::PermissionDenied("Screen Recording")) => {
                tracing::warn!(
                    "Screen Recording TCC permission not granted; opening System Settings"
                );
                open_screen_recording_settings();
                return;
            }
            Err(e) => {
                tracing::error!(error = %e, "display capture failed");
                return;
            }
        };

        for item in captured {
            let Some(monitor) = topology.monitor_by_id(item.display_id).cloned() else {
                continue;
            };
            let attrs = Window::default_attributes()
                .with_title("Schim Capture Overlay")
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_visible(true)
                .with_inner_size(LogicalSize::new(
                    monitor.logical_rect.width,
                    monitor.logical_rect.height,
                ))
                .with_position(LogicalPosition::new(
                    monitor.logical_rect.x,
                    monitor.logical_rect.y,
                ));

            let window = match event_loop.create_window(attrs) {
                Ok(w) => Arc::new(w),
                Err(e) => {
                    tracing::error!(error = %e, "failed to create overlay window");
                    continue;
                }
            };

            if let Err(e) = configure_capture_overlay_window(&*window, Some(monitor.logical_rect)) {
                tracing::error!(error = %e, "failed to configure capture overlay");
            }

            let doc_id = self.next_doc_id;
            self.next_doc_id += 1;

            match CaptureSession::new(
                &gpu,
                doc_id,
                started,
                intent,
                monitor,
                Arc::clone(&window),
                item.frame,
                &windows,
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
                    window.request_redraw();
                    self.capture_sessions.insert(wid, session);
                }
                Err(e) => {
                    tracing::error!(error = %e, "failed to create CaptureSession");
                }
            }
        }
    }

    fn close_all_capture_sessions(&mut self) {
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
            tray.set_has_pins(!self.pins.is_empty());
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
        self.update_pin_menu();
        self.release_gpu_memory_if_idle();
    }

    /// Once the last Schim window is gone, drops the whole GPU context (device, queue,
    /// vello renderer, pipelines) and trims libmalloc's small-block caches, so the menu-bar
    /// daemon idles small. Metal's per-queue command-buffer pools only grow, so keeping the
    /// device alive pinned tens of MB after every capture. The next window rebuilds the
    /// context (`ensure_gpu`) in ~10 ms, warm from the system shader cache.
    fn release_gpu_memory_if_idle(&mut self) {
        let idle = self.capture_sessions.is_empty()
            && self.pins.is_empty()
            && self.settings_win.is_none()
            && self.whats_new_win.is_none()
            && self.recording.is_none()
            && self.recording_done.is_none()
            && self.scroll_capture.is_none();
        if !idle || (self.gpu.is_none() && self.text_engine.is_none()) {
            return;
        }
        self.filters = None;
        self.gpu = None;
        self.text_engine = None;
        GpuContext::release_global();
        let heap = release_free_heap_memory();
        tracing::debug!(bytes = heap, "returned cached heap memory to the OS");
    }

    /// Runs OCR off the main thread, in the `--ocr-worker` child process; the result comes
    /// back as [`AppUserEvent::OcrDone`].
    fn spawn_ocr(&self, request: ocr_job::OcrRequest) {
        let proxy = self.proxy.clone();
        let spawned = ocr_job::spawn(request, ocr_worker::provider(), move |done| {
            let _ = proxy.send_event(AppUserEvent::OcrDone(Box::new(done)));
        });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "failed to start OCR thread");
        }
    }

    fn on_ocr_done(&mut self, done: ocr_job::OcrDone) {
        let window_id = match done.target {
            ocr_job::OcrTarget::Clipboard => {
                match done.result {
                    Ok(ocr_doc) => {
                        let merged = ocr_doc.merged_text();
                        if !merged.trim().is_empty() {
                            let _ = default_clipboard().copy_text(&merged);
                        }
                        tracing::info!(
                            lines = ocr_doc.lines.len(),
                            "quick OCR recognized and copied text to clipboard"
                        );
                    }
                    Err(e) => tracing::error!(error = %e, "quick OCR failed"),
                }
                return;
            }
            ocr_job::OcrTarget::Window(id) => id,
        };
        if let Some(session) = self.capture_sessions.get_mut(&window_id) {
            if let SessionAction::Redraw = session.on_ocr_done(done) {
                session.window.request_redraw();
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
            Err(e) => tracing::error!(error = %e, "failed to start recording"),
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
            let result = std::env::current_exe()
                .and_then(|exe| std::process::Command::new(exe).arg("--settings").spawn());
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
        let old_lang = self.config.language;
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
        self.config = new_cfg;
        self.config.apply_language();
        logging::apply_config(
            &self.config.logging,
            matches!(change, ConfigChange::Edit | ConfigChange::Reload),
        );
        let saved = if matches!(change, ConfigChange::Reload) {
            Ok(())
        } else {
            self.config.save()
        };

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
        let export_opts = self.config.screenshot_export_options();
        for session in self.capture_sessions.values_mut() {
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
                win.set_failed();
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
                self.set_update_status(UpdateStatus::Available(update));
                if !silent && let Some(sw) = &mut self.settings_win {
                    sw.set_status(
                        i18n::fill(i18n::t().update_status_available, &[&ver]),
                        false,
                    );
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
                            tracing::warn!(error = %message, "could not load post-update release notes");
                            wn.set_failed();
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

impl ApplicationHandler<AppUserEvent> for SchimApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.tray.is_none() {
            let p = self.proxy.clone();
            match PlatformStatusBar::new(&self.config.shortcuts, move |act| {
                let _ = p.send_event(AppUserEvent::Action(act));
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
                let _ = p.send_event(AppUserEvent::Action(act));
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
            self.user_event(event_loop, AppUserEvent::Action(action));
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
        let mut next_wake: Option<Instant> = None;
        let mut handle = |poll: TooltipPoll, window: &Window| match poll {
            TooltipPoll::Idle => {}
            TooltipPoll::Show => window.request_redraw(),
            TooltipPoll::At(at) => next_wake = Some(next_wake.map_or(at, |n| n.min(at))),
        };
        for session in self.capture_sessions.values_mut() {
            handle(session.poll_tooltip(now), &session.window);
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
            AppUserEvent::Action(SystemAction::StartCapture) => {
                tracing::info!("starting area capture");
                self.start_capture_session(event_loop, CaptureIntent::Standard);
            }
            AppUserEvent::Action(SystemAction::StartOcrCapture) => {
                tracing::info!("starting quick OCR capture");
                self.start_capture_session(event_loop, CaptureIntent::QuickOcr);
            }
            AppUserEvent::Action(SystemAction::StartRecording) => {
                if self.recording.is_some() {
                    self.stop_recording_session();
                } else {
                    let format = match self.config.default_recording_format {
                        RecordingFormatPref::Mp4 => RecordingFormat::Mp4,
                        RecordingFormatPref::Gif => RecordingFormat::Gif,
                    };
                    tracing::info!(?format, "starting area screen recording");
                    self.start_capture_session(event_loop, CaptureIntent::StartRecording(format));
                }
            }
            AppUserEvent::Action(SystemAction::StopRecording) => {
                self.stop_recording_session();
            }
            AppUserEvent::Action(SystemAction::UnlockAllPins) => {
                for pin in self.pins.values_mut() {
                    pin.set_mouse_passthrough(false);
                }
            }
            AppUserEvent::Action(SystemAction::ToggleCaptureCursor) => {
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
            AppUserEvent::Action(SystemAction::CloseAllPins) => {
                self.close_all_pins();
            }
            AppUserEvent::Action(SystemAction::OpenShortcutSettings) => {
                self.open_or_focus_settings_window(event_loop);
            }
            AppUserEvent::Action(SystemAction::ReloadConfig) => {
                self.reload_config_from_disk();
            }
            AppUserEvent::Action(SystemAction::OpenPreferencesHint) => {
                if !has_screen_capture_permission() {
                    open_screen_recording_settings();
                } else {
                    tracing::info!(
                        capture = %self.config.shortcuts.global_capture.display_macos(),
                        ocr = %self.config.shortcuts.global_ocr.display_macos(),
                        record = %self.config.shortcuts.global_record.display_macos(),
                        "Screen Recording permission granted"
                    );
                }
            }
            AppUserEvent::Action(SystemAction::CheckForUpdates) => {
                self.open_or_focus_settings_window(event_loop);
                if let Some(sw) = &mut self.settings_win {
                    sw.select_general();
                }
                if !self.update_status.is_busy() && self.update_status.available().is_none() {
                    self.start_update_check(false, None);
                }
            }
            AppUserEvent::Action(SystemAction::Quit) => {
                self.begin_shutdown(Shutdown::Quit, event_loop);
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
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
                        rec.render(&gpu, te);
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
                        done.render(&gpu, te);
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
                        sc.render(&gpu, te);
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
                    open_url_in_browser(GITHUB_RELEASES_PAGE_URL);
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
                    WindowEvent::KeyboardInput { event, .. } => sw.on_key_input(&event),
                    // The first frame can be skipped while the new window is still occluded;
                    // redraw once it becomes visible or the window stays blank.
                    WindowEvent::Occluded(false) => SettingsOutcome::Redraw,
                    WindowEvent::CloseRequested => SettingsOutcome::CloseWindow,
                    _ => SettingsOutcome::None,
                }
            } else {
                SettingsOutcome::None
            };
            match outcome {
                SettingsOutcome::None => {}
                SettingsOutcome::Redraw => {
                    if let Some(sw) = &self.settings_win {
                        sw.window.request_redraw();
                    }
                }
                SettingsOutcome::ConfigUpdated(..) | SettingsOutcome::UndoRequested => {
                    let (new_cfg, change) = if let SettingsOutcome::ConfigUpdated(cfg, change) =
                        outcome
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
                            && schim_core::paths_refer_to_same_dir(
                                &chosen,
                                &self.config.save_directory,
                            ) {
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
                    let _ = default_clipboard().copy_text(&text);
                    if let Some(sw) = &mut self.settings_win {
                        sw.set_status(i18n::t().settings_status_logs_copied.to_string(), false);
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
                                Err(e) => sw.set_status(
                                    i18n::fill(t.backup_failed, &[&e.to_string()]),
                                    true,
                                ),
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
                    let config_apply = updated_config
                        .map(|new_cfg| self.apply_config(new_cfg, ConfigChange::Edit));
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
                        .unwrap_or(GITHUB_RELEASES_PAGE_URL);
                    open_url_in_browser(url);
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
                SettingsOutcome::RestartAppRequested => {
                    self.begin_shutdown(Shutdown::Restart, event_loop);
                }
                SettingsOutcome::CloseWindow => {
                    self.settings_win = None;
                    self.release_gpu_memory_if_idle();
                }
            }
            return;
        }

        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        // 2. Capture overlay events
        if self.capture_sessions.contains_key(&window_id) {
            let mut action = SessionAction::None;
            let mut pending_auto_save = None;
            if let Some(session) = self.capture_sessions.get_mut(&window_id) {
                match event {
                    WindowEvent::RedrawRequested => {
                        let te = self.text_engine.get_or_insert_with(TextEngine::new);
                        session.render(&gpu, filters, te);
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
                pending_auto_save = session.take_auto_save_job();
                if let Some(request) = session.take_ocr_request() {
                    self.spawn_ocr(request);
                }
            }
            if let Some(job) = pending_auto_save {
                self.dispatch_auto_save_job(job);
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
                    self.start_recording_session(event_loop, &monitor, region_local, format);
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
                                        manual_save_dir: final_path
                                            .parent()
                                            .map(|p| p.to_path_buf()),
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
                        pin.render(&gpu, filters, te);
                    }
                    WindowEvent::Resized(size) => {
                        pin.resize_surface(&gpu, size.width, size.height);
                        pin.window.request_redraw();
                    }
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
        assert_eq!(res.state, RecordingClipboardState::Saved);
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
