//! Floating invisible-to-capture Scrolling ("Long") Screenshot side panel, click-through
//! region border overlay, and low-memory capture worker.
//!
//! Captures only the selected display sub-rectangle at a low cadence while the user scrolls
//! manually, incrementally stitching new strips into `QOI + LZ4` compressed chunks via
//! [`schim_core::ScrollStitcher`]. A bounded rolling-tail preview (`<= 576 KB`) updates in
//! real time beside the capture frame, and final Save/Copy streams chunks directly into
//! `png::StreamWriter` so the full uncompressed RGBA image never needs to be materialized in RAM.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::floating::{Appearance, Panel, panel_origin};
use schim_core::{
    AutoSaveCaptureKind, CoreError, DisplayId, LogicalRect, MonitorInfo, PointF, RectF,
    ScreenshotExportOptions, ScreenshotFormat, ScreenshotSaveKind, ScrollCaptureQuality,
    ScrollCaptureRateMode, ScrollCaptureSpeed, ScrollStitcher, StitchOutcome,
    create_unique_temp_file_in, default_screenshot_filename, ensure_screenshot_extension,
};
use schim_pal::paths::default_auto_save_dir;
use schim_pal::platform::{
    PlatformScrollFrameOverlay, configure_capture_overlay_window, open_region_capturer,
};
use schim_render::{
    BaseDraw, BaseLayer, GpuContext, Scene, ScrollHudButtonKind, ScrollHudLayout, ScrollHudView,
    ScrollWarning, TextEngine, WindowSurface, draw_scroll_capture_hud,
    encode_jpeg_rgb_to_writer_ex, peniko,
};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::Window;

use crate::auto_save::{
    AutoSaveEvent, AutoSaveJob, AutoSavePayload, stream_auto_save_with_fallback,
    write_auto_save_sync,
};
use crate::config::AutoSaveConfig;

/// Auto-save parameters passed into [`ScrollCaptureSession::finish`].
pub struct ScrollAutoSave {
    pub config: AutoSaveConfig,
    pub run_cleanup: bool,
    pub on_event: Box<dyn FnOnce(AutoSaveEvent) + Send>,
}

/// Polling cadence bounds for [`ScrollCaptureRateMode::Auto`].
const AUTO_MIN_MS: u64 = 70;
const AUTO_BASE_MS: u64 = 130;
const AUTO_MAX_MS: u64 = 260;

/// Upper bound on intermediate RGB8 buffer size during JPEG export to prevent OOM panics.
const MAX_JPEG_RGB_BYTES: usize = 256 * 1024 * 1024;

/// User-configured polling cadence, output quality, and file export format passed into [`ScrollCaptureSession::start`].
#[derive(Debug, Clone, Copy)]
pub struct ScrollCapturePrefs {
    pub rate_mode: ScrollCaptureRateMode,
    pub manual_speed: ScrollCaptureSpeed,
    pub quality: ScrollCaptureQuality,
    pub screenshot_export: ScreenshotExportOptions,
}

/// Computes the next polling interval based on either a fixed manual tier or adaptive scroll activity.
struct PollCadence {
    prefs: ScrollCapturePrefs,
    viewport_phys_h: u32,
    current_ms: u64,
    idle_streak: u32,
}

impl PollCadence {
    fn new(prefs: ScrollCapturePrefs, viewport_phys_h: u32) -> Self {
        let initial_ms = match prefs.rate_mode {
            ScrollCaptureRateMode::Auto => AUTO_BASE_MS,
            ScrollCaptureRateMode::Manual => prefs.manual_speed.interval_ms(),
        };
        Self {
            prefs,
            viewport_phys_h: viewport_phys_h.max(1),
            current_ms: initial_ms,
            idle_streak: 0,
        }
    }

    fn current_interval(&self) -> Duration {
        Duration::from_millis(self.current_ms)
    }

    fn update(&mut self, outcome: StitchOutcome) {
        if self.prefs.rate_mode == ScrollCaptureRateMode::Manual {
            self.current_ms = self.prefs.manual_speed.interval_ms();
            return;
        }
        match outcome {
            StitchOutcome::Initialized => {
                self.idle_streak = 0;
                self.current_ms = AUTO_BASE_MS;
            }
            StitchOutcome::NoMatch => {
                // Scrolled too fast: immediately boost to fastest cadence to catch overlap.
                self.idle_streak = 0;
                self.current_ms = AUTO_MIN_MS;
            }
            StitchOutcome::Appended { appended_rows } => {
                self.idle_streak = 0;
                if appended_rows.saturating_mul(3) >= self.viewport_phys_h {
                    self.current_ms = AUTO_MIN_MS;
                } else if appended_rows.saturating_mul(6) >= self.viewport_phys_h {
                    self.current_ms = 105;
                } else {
                    self.current_ms = AUTO_BASE_MS;
                }
            }
            StitchOutcome::Unchanged => {
                self.idle_streak = self.idle_streak.saturating_add(1);
                if self.idle_streak >= 3 {
                    self.current_ms = (self.current_ms + 35).min(AUTO_MAX_MS);
                }
            }
            StitchOutcome::MaxHeightReached | StitchOutcome::MemoryLimitReached => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollHudOutcome {
    None,
    FinishSave,
    FinishSaveAs,
    FinishCopy,
    Pin,
    Cancel,
}

#[derive(Debug)]
enum StreamPngError {
    Core(CoreError),
    Png(png::EncodingError),
    Io(io::Error),
}

impl From<CoreError> for StreamPngError {
    fn from(e: CoreError) -> Self {
        Self::Core(e)
    }
}

impl std::fmt::Display for StreamPngError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Core(e) => write!(f, "{e}"),
            Self::Png(e) => write!(f, "{e}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// Backing stitcher ownership for a scrolling capture session.
///
/// While capturing, a worker thread owns the `ScrollStitcher`. Once the user opens Save As
/// (or finishes), the worker is stopped and joined cleanly into an `Arc<ScrollStitcher>` so
/// cancelling or retrying Save As never discards stitched rows or detaches the capture thread.
enum ScrollCaptureSource {
    Running(JoinHandle<ScrollStitcher>),
    Frozen(Arc<ScrollStitcher>),
}

impl ScrollCaptureSource {
    fn pin<T>(
        &mut self,
        rows: u32,
        stop: &AtomicBool,
        create: impl FnOnce(Arc<ScrollStitcher>) -> Result<T, String>,
    ) -> Result<T, String> {
        if rows == 0 {
            return Err("scroll capture has no rows yet".into());
        }
        let image = self.freeze(stop)?;
        if image.total_height() == 0 {
            return Err("scroll capture finished with no rows".into());
        }
        create(image)
    }

    fn freeze(&mut self, stop_flag: &AtomicBool) -> Result<Arc<ScrollStitcher>, String> {
        match self {
            Self::Frozen(stitcher) => Ok(Arc::clone(stitcher)),
            Self::Running(_) => {
                stop_flag.store(true, Ordering::Release);
                // Temporarily replace with an empty frozen placeholder only while taking ownership.
                let prev = std::mem::replace(
                    self,
                    Self::Frozen(Arc::new(
                        ScrollStitcher::new(1, 1.0).expect("1px placeholder stitcher"),
                    )),
                );
                let Self::Running(worker) = prev else {
                    unreachable!();
                };
                worker.thread().unpark();
                let stitcher = worker
                    .join()
                    .map_err(|_| "scroll capture worker panicked".to_string())?;
                let arc = Arc::new(stitcher);
                *self = Self::Frozen(Arc::clone(&arc));
                Ok(arc)
            }
        }
    }

    fn is_frozen(&self) -> bool {
        matches!(self, Self::Frozen(_))
    }
}

/// Active scrolling screenshot session: click-through native border around the capture area
/// plus a floating side panel showing live stitched preview and Save/Copy/Cancel controls.
pub struct ScrollCaptureSession {
    global_region: LogicalRect,
    pub window: Arc<Window>,
    appearance: Appearance,
    win_surface: WindowSurface<'static>,
    /// Native click-through border highlighting the capture region (0 GPU swapchain overhead).
    frame_overlay: Option<PlatformScrollFrameOverlay>,
    scale_factor: f32,
    viewport_logical: (f32, f32),
    cursor_view: PointF,
    modifiers: ModifiersState,
    hovered_button: Option<ScrollHudButtonKind>,
    hud_layout: ScrollHudLayout,
    scene: Scene,
    save_dir: PathBuf,
    scroll_quality: ScrollCaptureQuality,
    screenshot_export: ScreenshotExportOptions,
    stitched_width: u32,
    stitched_height: Arc<AtomicU32>,
    frame_count: Arc<AtomicU32>,
    warning: Arc<Mutex<Option<ScrollWarning>>>,
    preview_layer: Option<BaseLayer>,
    pending_preview: Arc<Mutex<Option<schim_core::RgbaFrame>>>,
    stop_flag: Arc<AtomicBool>,
    source: Option<ScrollCaptureSource>,
}

impl ScrollCaptureSession {
    pub fn start(
        event_loop: &ActiveEventLoop,
        gpu: &GpuContext,
        monitor: &MonitorInfo,
        region_local: LogicalRect,
        save_dir: PathBuf,
        prefs: ScrollCapturePrefs,
        on_update: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let capturer = open_region_capturer(DisplayId(monitor.id.0), region_local)
            .map_err(|e| format!("failed to open region capturer: {e}"))?;
        let (phys_w, phys_h) = capturer.dimensions();
        let cap_scale = capturer.scale_factor();

        let scroll_quality = prefs.quality.normalized();
        let mut stitcher = ScrollStitcher::with_limits(
            phys_w,
            cap_scale,
            scroll_quality.max_stitch_memory_bytes(),
        )
        .map_err(|e| format!("failed to create scroll stitcher: {e}"))?;
        let pending_preview = Arc::new(Mutex::new(None));
        let stitched_height = Arc::new(AtomicU32::new(0));
        let frame_count = Arc::new(AtomicU32::new(0));
        let warning = Arc::new(Mutex::new(None));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let global_region = LogicalRect::new(
            monitor.logical_rect.x + region_local.x,
            monitor.logical_rect.y + region_local.y,
            region_local.width,
            region_local.height,
        );
        let frame_overlay = match PlatformScrollFrameOverlay::open(global_region) {
            Ok(overlay) => Some(overlay),
            Err(e) => {
                tracing::warn!(error = %e, "could not open scroll region border overlay");
                None
            }
        };

        // Place the compact preview + control panel beside the capture region (right side first,
        // falling back to left side so it does not cover the scrolling content).
        let hud_w = 224.0;
        let hud_h = region_local.height.clamp(312.0, 440.0);
        let (hud_x, hud_y) = panel_origin(
            Panel::Scroll,
            monitor.logical_rect,
            global_region,
            (hud_w, hud_h),
        );

        let attrs = Window::default_attributes()
            .with_title("Schim Scroll Capture")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_visible(true)
            .with_inner_size(LogicalSize::new(hud_w, hud_h))
            .with_position(LogicalPosition::new(hud_x, hud_y));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("failed to create scroll HUD window: {e}"))?,
        );
        let hud_rect = LogicalRect::new(hud_x, hud_y, hud_w, hud_h);
        let placement = configure_capture_overlay_window(&*window, Some(hud_rect));
        #[cfg(windows)]
        placement.map_err(|e| format!("failed to place scroll HUD: {e}"))?;
        #[cfg(not(windows))]
        let _ = placement;

        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        let preview_slot = Arc::clone(&pending_preview);
        let height_c = Arc::clone(&stitched_height);
        let count_c = Arc::clone(&frame_count);
        let warn_c = Arc::clone(&warning);
        let stop_c = Arc::clone(&stop_flag);

        let worker = thread::spawn(move || {
            let mut published_revision = 0;
            let mut cadence = PollCadence::new(prefs, phys_h);
            // Brief initial settle so the capture overlay has completely closed before frame 0.
            thread::park_timeout(Duration::from_millis(80));
            while !stop_c.load(Ordering::SeqCst) {
                let tick = Instant::now();
                let result = capturer
                    .capture_frame()
                    .map_err(|e| format!("capture: {e}"))
                    .and_then(|frame| {
                        stitcher
                            .push_frame(frame)
                            .map_err(|e| format!("stitch: {e}"))
                    });
                let outcome = match result {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        tracing::warn!(%error, "scroll capture interrupted");
                        *warn_c.lock().unwrap() = Some(ScrollWarning::Interrupted);
                        on_update();
                        break;
                    }
                };
                {
                    cadence.update(outcome);
                    let changed = match outcome {
                        StitchOutcome::Initialized | StitchOutcome::Appended { .. } => {
                            height_c.store(stitcher.total_height(), Ordering::Relaxed);
                            count_c.store(stitcher.frame_count(), Ordering::Relaxed);
                            let revision = stitcher.preview_revision();
                            if published_revision != revision {
                                let snapshot = stitcher.preview_snapshot();
                                *preview_slot.lock().unwrap() = snapshot;
                                published_revision = revision;
                            }
                            *warn_c.lock().unwrap() = None;
                            true
                        }
                        StitchOutcome::NoMatch => {
                            warn_c.lock().unwrap().replace(ScrollWarning::TooFast)
                                != Some(ScrollWarning::TooFast)
                        }
                        StitchOutcome::MaxHeightReached | StitchOutcome::MemoryLimitReached => {
                            *warn_c.lock().unwrap() = Some(ScrollWarning::Limit);
                            on_update();
                            break;
                        }
                        StitchOutcome::Unchanged => false,
                    };
                    if changed {
                        on_update();
                    }
                }
                let elapsed = tick.elapsed();
                let target = cadence.current_interval();
                if elapsed < target {
                    thread::park_timeout(target - elapsed);
                }
            }
            stitcher
        });

        Ok(Self {
            global_region,
            window,
            appearance: Appearance::default(),
            win_surface,
            frame_overlay,
            scale_factor: monitor.scale_factor,
            viewport_logical: (hud_w as f32, hud_h as f32),
            cursor_view: PointF::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            hovered_button: None,
            hud_layout: ScrollHudLayout::default(),
            scene: Scene::new(),
            save_dir,
            scroll_quality,
            screenshot_export: prefs.screenshot_export,
            stitched_width: phys_w,
            stitched_height,
            frame_count,
            warning,
            preview_layer: None,
            pending_preview,
            stop_flag,
            source: Some(ScrollCaptureSource::Running(worker)),
        })
    }

    pub fn pin(
        &mut self,
        events: &ActiveEventLoop,
        gpu: &GpuContext,
    ) -> Result<crate::scroll_pin::ScrollPin, String> {
        self.source
            .as_mut()
            .ok_or("scroll capture already finished")?
            .pin(
                self.stitched_height.load(Ordering::Relaxed),
                &self.stop_flag,
                |image| {
                    crate::scroll_pin::ScrollPin::create(events, gpu, image, self.global_region)
                },
            )
    }

    pub fn resize(&mut self, gpu: &GpuContext, width: u32, height: u32) {
        self.scale_factor = self.window.scale_factor().max(1.) as f32;
        gpu.resize_surface(&mut self.win_surface, width, height);
        self.viewport_logical = (
            width as f32 / self.scale_factor.max(0.1),
            height as f32 / self.scale_factor.max(0.1),
        );
    }

    pub fn on_theme_changed(&mut self, theme: winit::window::Theme) {
        self.appearance.changed(theme);
        self.window.request_redraw();
    }

    pub fn render(
        &mut self,
        gpu: &GpuContext,
        text_engine: &mut TextEngine,
        theme: schim_core::ThemeMode,
    ) {
        // Upload the compact rolling-tail preview texture only when new rows were stitched.
        let snapshot = self.pending_preview.lock().unwrap().take();
        if let Some(frame) = snapshot {
            self.preview_layer = Some(BaseLayer::from_frame(gpu, &frame));
        }

        let warning = *self.warning.lock().unwrap();
        if let Some(overlay) = &self.frame_overlay {
            overlay.set_warning(warning.is_some());
        }

        let (display_w, display_h) = self.scroll_quality.scaled_dimensions(
            self.stitched_width,
            self.stitched_height.load(Ordering::Relaxed),
        );
        let view = ScrollHudView {
            hovered_button: self.hovered_button,
            viewport_logical: self.viewport_logical,
            dark: self.appearance.dark(theme, &self.window),
            scale_factor: self.scale_factor,
            stitched_width: display_w,
            stitched_height: display_h,
            frame_count: self.frame_count.load(Ordering::Relaxed),
            preview_aspect: self
                .preview_layer
                .as_ref()
                .map(|layer| layer.width() as f32 / layer.height() as f32),
            warning,
        };
        self.hud_layout = draw_scroll_capture_hud(&mut self.scene, &view, text_engine);

        let scale = self.scale_factor.max(0.1);
        let base_draw = self.preview_layer.as_ref().map(|layer| {
            let pr = self.hud_layout.preview_rect;
            let dest_x = pr.x * scale;
            let dest_y = pr.y * scale;
            let dest_w = (pr.width * scale).max(1.0);
            let dest_h = (pr.height * scale).max(1.0);

            let lw = layer.width().max(1) as f32;
            let lh = layer.height().max(1) as f32;
            let px_per_src = dest_w / lw;
            let full_disp_h = lh * px_per_src;

            if full_disp_h <= dest_h {
                BaseDraw {
                    layer,
                    dest: RectF::new(dest_x, dest_y, dest_w, full_disp_h),
                    src: RectF::new(0.0, 0.0, lw, lh),
                }
            } else {
                // Auto-scroll preview to show the latest stitched bottom tail.
                let visible_src_h = (dest_h / px_per_src).min(lh);
                BaseDraw {
                    layer,
                    dest: RectF::new(dest_x, dest_y, dest_w, dest_h),
                    src: RectF::new(0.0, (lh - visible_src_h).max(0.0), lw, visible_src_h),
                }
            }
        });

        let _ = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            peniko::Color::TRANSPARENT,
            base_draw,
        );
    }

    pub fn set_modifiers(&mut self, mods: ModifiersState) {
        self.modifiers = mods;
    }

    pub fn on_cursor_moved(&mut self, x: f64, y: f64) {
        self.cursor_view = PointF::new(
            x as f32 / self.scale_factor.max(0.1),
            y as f32 / self.scale_factor.max(0.1),
        );
        let hovered = self.hud_layout.hit_test(self.cursor_view);
        if hovered != self.hovered_button {
            self.hovered_button = hovered;
            self.window.request_redraw();
        }
    }

    pub fn on_cursor_left(&mut self) {
        if self.hovered_button.take().is_some() {
            self.window.request_redraw();
        }
    }

    pub fn on_mouse_input(&mut self, state: ElementState, button: MouseButton) -> ScrollHudOutcome {
        if state != ElementState::Pressed || button != MouseButton::Left {
            return ScrollHudOutcome::None;
        }
        match self.hud_layout.hit_test(self.cursor_view) {
            Some(ScrollHudButtonKind::Save) => ScrollHudOutcome::FinishSave,
            Some(ScrollHudButtonKind::SaveAs) => ScrollHudOutcome::FinishSaveAs,
            Some(ScrollHudButtonKind::Pin) => ScrollHudOutcome::Pin,
            Some(ScrollHudButtonKind::Copy) => ScrollHudOutcome::FinishCopy,
            Some(ScrollHudButtonKind::Cancel) => ScrollHudOutcome::Cancel,
            None => {
                let _ = self.window.drag_window();
                ScrollHudOutcome::None
            }
        }
    }

    pub fn on_key_input(&self, event: &KeyEvent) -> ScrollHudOutcome {
        if event.state != ElementState::Pressed {
            return ScrollHudOutcome::None;
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => ScrollHudOutcome::Cancel,
            Key::Named(NamedKey::Enter) => ScrollHudOutcome::FinishCopy,
            Key::Character(ch)
                if crate::settings_window::primary_modifier(self.modifiers)
                    && self.modifiers.shift_key()
                    && ch.eq_ignore_ascii_case("s") =>
            {
                ScrollHudOutcome::FinishSaveAs
            }
            _ => ScrollHudOutcome::None,
        }
    }

    fn signal_stop(&self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(ScrollCaptureSource::Running(worker)) = &self.source {
            worker.thread().unpark();
        }
    }

    pub fn is_frozen(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(ScrollCaptureSource::is_frozen)
    }

    /// Release native windows on the UI thread. The returned task owns only CPU state.
    pub fn finish(
        mut self,
        save: bool,
        auto_save: Option<ScrollAutoSave>,
    ) -> impl FnOnce() -> Result<crate::CaptureOutput, String> {
        self.signal_stop();
        let source = self.source.take().expect("active scroll source");
        let save_dir = self.save_dir.clone();
        let scroll_quality = self.scroll_quality;
        let screenshot_export = self.screenshot_export;
        move || {
            let stitcher: Arc<ScrollStitcher> = match source {
                ScrollCaptureSource::Running(worker) => Arc::new(
                    worker
                        .join()
                        .map_err(|_| "scroll capture worker panicked")?,
                ),
                ScrollCaptureSource::Frozen(s) => s,
            };
            if stitcher.total_height() == 0 {
                return Err("scroll capture finished with no rows".into());
            }
            if save {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let filename = default_screenshot_filename(
                    ScreenshotSaveKind::Long,
                    ts,
                    screenshot_export.format,
                );
                let path = save_dir.join(filename);
                write_stitcher_to_file(&stitcher, scroll_quality, screenshot_export, &path, true)?;
                if let Some(auto) = auto_save {
                    let fallback = default_auto_save_dir();
                    let job = AutoSaveJob {
                        kind: AutoSaveCaptureKind::Long,
                        payload: AutoSavePayload::CopyExistingFile(path.clone()),
                        manual_save_dir: Some(save_dir),
                        export: screenshot_export,
                    };
                    if let Some(ev) =
                        write_auto_save_sync(&auto.config, &fallback, job, auto.run_cleanup)
                    {
                        (auto.on_event)(ev);
                    }
                }
                Ok(crate::CaptureOutput::File(path))
            } else {
                // Clipboard copy stays lossless PNG while honoring the configured scroll quality.
                let mut png = Vec::new();
                stream_stitcher_to_png(&stitcher, scroll_quality, &mut png)
                    .map_err(|e| e.to_string())?;
                if let Some(auto) = auto_save {
                    let fallback = default_auto_save_dir();
                    let ev = match screenshot_export.format {
                        ScreenshotFormat::Png => stream_auto_save_with_fallback(
                            &auto.config,
                            &fallback,
                            AutoSaveCaptureKind::Long,
                            screenshot_export,
                            auto.run_cleanup,
                            |writer| writer.write_all(&png).map_err(|e| e.to_string()),
                        ),
                        ScreenshotFormat::Jpeg => stream_auto_save_with_fallback(
                            &auto.config,
                            &fallback,
                            AutoSaveCaptureKind::Long,
                            screenshot_export,
                            auto.run_cleanup,
                            |writer| {
                                write_stitcher_to_jpeg(
                                    &stitcher,
                                    scroll_quality,
                                    writer,
                                    screenshot_export.jpeg_quality,
                                )
                            },
                        ),
                    };
                    if let Some(ev) = ev {
                        (auto.on_event)(ev);
                    }
                }
                Ok(crate::CaptureOutput::Png(png))
            }
        }
    }

    /// Stops capture (joining the worker once), hides the HUD and border overlay so the modal
    /// `NSSavePanel` appears cleanly, and keeps the frozen `ScrollStitcher` alive on `self` so
    /// cancelling or failing Save As can restore the HUD without losing any stitched content.
    pub fn prepare_save_as(&mut self) -> Result<PendingScrollSaveAs, String> {
        let source = self
            .source
            .as_mut()
            .ok_or_else(|| "scroll capture already finished".to_string())?;
        let stitcher = source.freeze(&self.stop_flag)?;
        if stitcher.total_height() == 0 {
            return Err("scroll capture finished with no rows".into());
        }
        self.frame_overlay = None;
        self.window.set_visible(false);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let default_name = default_screenshot_filename(
            ScreenshotSaveKind::Long,
            ts,
            self.screenshot_export.format,
        );
        Ok(PendingScrollSaveAs {
            stitcher,
            scroll_quality: self.scroll_quality,
            screenshot_export: self.screenshot_export,
            default_name,
        })
    }

    /// Restores the frozen scroll HUD after Save As is cancelled or fails so the user can retry
    /// Save, Save As, or Copy without losing the stitched image.
    pub fn restore_after_save_as(&self) {
        self.window.set_visible(true);
        let _ = configure_capture_overlay_window(&*self.window, None);
        self.window.request_redraw();
    }
}

/// CPU-only handle to a frozen scroll capture awaiting a Save As destination from the user.
pub struct PendingScrollSaveAs {
    stitcher: Arc<ScrollStitcher>,
    scroll_quality: ScrollCaptureQuality,
    screenshot_export: ScreenshotExportOptions,
    default_name: String,
}

impl PendingScrollSaveAs {
    pub fn default_name(&self) -> &str {
        &self.default_name
    }

    pub fn format(&self) -> ScreenshotFormat {
        self.screenshot_export.format
    }

    pub fn finish_to_path(
        self,
        chosen_path: PathBuf,
        auto_save: Option<ScrollAutoSave>,
    ) -> impl FnOnce() -> Result<crate::CaptureOutput, String> {
        let stitcher = self.stitcher;
        let scroll_quality = self.scroll_quality;
        let screenshot_export = self.screenshot_export;
        move || {
            if stitcher.total_height() == 0 {
                return Err("scroll capture finished with no rows".into());
            }
            let path = ensure_screenshot_extension(&chosen_path, screenshot_export.format);
            write_stitcher_to_file(&stitcher, scroll_quality, screenshot_export, &path, false)?;
            if let Some(auto) = auto_save {
                let fallback = default_auto_save_dir();
                let job = AutoSaveJob {
                    kind: AutoSaveCaptureKind::Long,
                    payload: AutoSavePayload::CopyExistingFile(path.clone()),
                    manual_save_dir: path.parent().map(|p| p.to_path_buf()),
                    export: screenshot_export,
                };
                if let Some(ev) =
                    write_auto_save_sync(&auto.config, &fallback, job, auto.run_cleanup)
                {
                    (auto.on_event)(ev);
                }
            }
            Ok(crate::CaptureOutput::SavedAs(path))
        }
    }
}

fn validate_jpeg_export_limits(
    width: u32,
    height: u32,
    max_rgb_bytes: usize,
) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err(format!("invalid JPEG dimensions: {width}x{height}"));
    }
    if width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
        return Err(format!(
            "long screenshot ({width}x{height}) exceeds JPEG 65535px dimension limit; use PNG or lower quality"
        ));
    }
    let rgb_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(3))
        .ok_or_else(|| format!("JPEG dimensions overflow buffer size: {width}x{height}"))?;
    if rgb_len > max_rgb_bytes {
        return Err(format!(
            "long screenshot ({width}x{height}) exceeds JPEG memory limit; use PNG or lower quality"
        ));
    }
    Ok(rgb_len)
}

fn write_stitcher_to_file(
    stitcher: &ScrollStitcher,
    quality: ScrollCaptureQuality,
    export: ScreenshotExportOptions,
    path: &Path,
    create_new: bool,
) -> Result<(), String> {
    write_stitcher_to_file_with_jpeg_limit(
        stitcher,
        quality,
        export,
        path,
        create_new,
        MAX_JPEG_RGB_BYTES,
    )
}

fn write_stitcher_to_file_with_jpeg_limit(
    stitcher: &ScrollStitcher,
    quality: ScrollCaptureQuality,
    export: ScreenshotExportOptions,
    path: &Path,
    create_new: bool,
    max_jpeg_rgb_bytes: usize,
) -> Result<(), String> {
    // Validate dimensions and encoder limits BEFORE touching disk or creating/truncating any file.
    if stitcher.total_height() == 0 {
        return Err("scroll capture finished with no rows".into());
    }
    let (out_w, out_h) = quality.scaled_dimensions(stitcher.width(), stitcher.total_height());
    if export.format == ScreenshotFormat::Jpeg {
        validate_jpeg_export_limits(out_w, out_h, max_jpeg_rgb_bytes)?;
    }
    if path.is_dir() {
        return Err("destination path is a directory".into());
    }

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if parent != Path::new(".") {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    if create_new {
        let file = File::create_new(path).map_err(|e| e.to_string())?;
        let mut writer = BufWriter::new(file);
        let result: Result<(), String> = match export.format {
            ScreenshotFormat::Png => stream_stitcher_to_png(stitcher, quality, &mut writer)
                .and_then(|()| writer.flush().map_err(StreamPngError::Io))
                .map_err(|e| e.to_string()),
            ScreenshotFormat::Jpeg => write_stitcher_to_jpeg_with_limit(
                stitcher,
                quality,
                &mut writer,
                export.jpeg_quality,
                max_jpeg_rgb_bytes,
            )
            .and_then(|()| writer.flush().map_err(|e| e.to_string())),
        };
        let sync_res = result.and_then(|()| {
            writer
                .into_inner()
                .map_err(|e| e.into_error().to_string())
                .and_then(|f| f.sync_all().map_err(|e| e.to_string()))
        });
        if let Err(e) = sync_res {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        return Ok(());
    }

    // Overwrite mode (Save As): stage into a unique temporary file in the same directory,
    // sync to disk, and atomically rename over `path`. On any failure, remove ONLY the temp
    // file so an existing user file at `path` is never truncated or deleted.
    let (tmp_path, tmp_file) =
        create_unique_temp_file_in(parent, ".schim_scroll").map_err(|e| e.to_string())?;
    let mut writer = BufWriter::new(tmp_file);
    let encode_res: Result<(), String> = match export.format {
        ScreenshotFormat::Png => stream_stitcher_to_png(stitcher, quality, &mut writer)
            .and_then(|()| writer.flush().map_err(StreamPngError::Io))
            .map_err(|e| e.to_string()),
        ScreenshotFormat::Jpeg => write_stitcher_to_jpeg_with_limit(
            stitcher,
            quality,
            &mut writer,
            export.jpeg_quality,
            max_jpeg_rgb_bytes,
        )
        .and_then(|()| writer.flush().map_err(|e| e.to_string())),
    };
    let sync_res = encode_res.and_then(|()| {
        writer
            .into_inner()
            .map_err(|e| e.into_error().to_string())
            .and_then(|f| f.sync_all().map_err(|e| e.to_string()))
    });
    if let Err(e) = sync_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e.to_string());
    }
    Ok(())
}

impl Drop for ScrollCaptureSession {
    fn drop(&mut self) {
        self.signal_stop();
        if let Some(ScrollCaptureSource::Running(worker)) = self.source.take() {
            let _ = worker.join();
        }
    }
}

/// Encodes all compressed strips of `stitcher` into PNG format at `quality` resolution
/// with Retina-aware `pHYs` DPI metadata, without materializing the full uncompressed RGBA image.
fn stream_stitcher_to_png<W: Write>(
    stitcher: &ScrollStitcher,
    quality: ScrollCaptureQuality,
    writer: &mut W,
) -> Result<(), StreamPngError> {
    let (out_w, out_h) = quality.scaled_dimensions(stitcher.width(), stitcher.total_height());
    let eff_scale = quality.effective_scale_factor(stitcher.scale_factor());
    let mut encoder = png::Encoder::new(writer, out_w, out_h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let compression = match quality.normalized() {
        ScrollCaptureQuality::Compact => png::Compression::default(),
        _ => png::Compression::Fast,
    };
    encoder.set_compression(compression);
    let ppm = ((72.0 * eff_scale) / 0.0254).round().max(1.0) as u32;
    encoder.set_pixel_dims(Some(png::PixelDimensions {
        xppu: ppm,
        yppu: ppm,
        unit: png::Unit::Meter,
    }));
    let mut header = encoder.write_header().map_err(StreamPngError::Png)?;
    let mut stream = header.stream_writer().map_err(StreamPngError::Png)?;
    stitcher.for_each_scaled_rgba_chunk::<StreamPngError, _>(quality, |_h, rgba| {
        stream.write_all(rgba).map_err(StreamPngError::Io)
    })?;
    stream.finish().map_err(StreamPngError::Png)?;
    header.finish().map_err(StreamPngError::Png)
}

/// Encodes all compressed strips of `stitcher` into a baseline JPEG (3 bytes/px RGB buffer)
/// honoring `quality` scaling, effective JPEG quality, and 4:4:4 chroma subsampling when crisp.
fn write_stitcher_to_jpeg<W: Write>(
    stitcher: &ScrollStitcher,
    quality: ScrollCaptureQuality,
    writer: &mut W,
    base_jpeg_quality: u8,
) -> Result<(), String> {
    write_stitcher_to_jpeg_with_limit(
        stitcher,
        quality,
        writer,
        base_jpeg_quality,
        MAX_JPEG_RGB_BYTES,
    )
}

fn write_stitcher_to_jpeg_with_limit<W: Write>(
    stitcher: &ScrollStitcher,
    quality: ScrollCaptureQuality,
    writer: &mut W,
    base_jpeg_quality: u8,
    max_rgb_bytes: usize,
) -> Result<(), String> {
    let (width, height) = quality.scaled_dimensions(stitcher.width(), stitcher.total_height());
    let rgb_len = validate_jpeg_export_limits(width, height, max_rgb_bytes)?;
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(rgb_len)
        .map_err(|_| format!("insufficient memory for {width}x{height} JPEG export"))?;
    stitcher
        .for_each_scaled_rgba_chunk::<CoreError, _>(quality, |_h, rgba| {
            for px in rgba.as_chunks::<4>().0 {
                if px[3] == 255 {
                    rgb.extend_from_slice(&px[..3]);
                } else {
                    let a = u16::from(px[3]);
                    let inv = 255 - a;
                    rgb.push(((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8);
                    rgb.push(((u16::from(px[1]) * a + 255 * inv + 127) / 255) as u8);
                    rgb.push(((u16::from(px[2]) * a + 255 * inv + 127) / 255) as u8);
                }
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let eff_scale = quality.effective_scale_factor(stitcher.scale_factor());
    let eff_q = quality.effective_jpeg_quality(base_jpeg_quality);
    let chroma_444 = quality.use_jpeg_444(eff_q);
    encode_jpeg_rgb_to_writer_ex(writer, width, height, eff_scale, &rgb, eff_q, chroma_444)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_scale_scroll_exports_overlap_once() {
        let mut stitcher = ScrollStitcher::new(240, 1.5).unwrap();
        let mut seed = 23_u32;
        let page: Vec<u8> = (0..240 * 390)
            .flat_map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = (seed >> 24) as u8;
                [v, v, v, 255]
            })
            .collect();
        for offset in [0, 0, 90] {
            let data = page[offset * 960..(offset + 300) * 960].to_vec();
            stitcher
                .push_frame(schim_core::RgbaFrame::new(240, 300, 1.5, data).unwrap())
                .unwrap();
        }
        let mut png = Vec::new();
        stream_stitcher_to_png(&stitcher, ScrollCaptureQuality::Original, &mut png).unwrap();
        let mut reader = png::Decoder::new(io::Cursor::new(png)).read_info().unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded).unwrap();
        assert_eq!(decoded.len(), page.len());
        assert!(decoded == page);
    }

    #[test]
    fn finished_png_contains_all_rows_and_the_end_chunk() {
        let mut stitcher = ScrollStitcher::new(32, 2.0).unwrap();
        let pixels: Vec<u8> = (0..32 * 600 * 4).map(|i| (i % 251) as u8).collect();
        stitcher
            .push_frame(schim_core::RgbaFrame::new(32, 600, 2.0, pixels.clone()).unwrap())
            .unwrap();
        let mut png = Vec::new();
        stream_stitcher_to_png(&stitcher, ScrollCaptureQuality::Original, &mut png).unwrap();
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        let mut reader = png::Decoder::new(io::Cursor::new(png)).read_info().unwrap();
        let expected_ppm = ((72.0 * 2.0) / 0.0254_f32).round() as u32;
        let dims = reader.info().pixel_dims.expect("missing pHYs DPI metadata");
        assert_eq!((dims.xppu, dims.yppu), (expected_ppm, expected_ppm));
        assert!(matches!(dims.unit, png::Unit::Meter));
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut decoded).unwrap();
        assert_eq!(decoded, pixels);

        // Compact tier downscales to 50% with matching 1x DPI metadata.
        let mut compact_png = Vec::new();
        stream_stitcher_to_png(&stitcher, ScrollCaptureQuality::Compact, &mut compact_png).unwrap();
        let compact_reader = png::Decoder::new(io::Cursor::new(compact_png))
            .read_info()
            .unwrap();
        assert_eq!(
            (compact_reader.info().width, compact_reader.info().height),
            (16, 300)
        );
        let compact_ppm = ((72.0 * 1.0) / 0.0254_f32).round() as u32;
        let cdims = compact_reader
            .info()
            .pixel_dims
            .expect("missing compact pHYs DPI metadata");
        assert_eq!((cdims.xppu, cdims.yppu), (compact_ppm, compact_ppm));
        assert!(matches!(cdims.unit, png::Unit::Meter));
    }

    #[test]
    fn auto_cadence_adapts_to_scroll_activity_and_idle() {
        let mut cadence = PollCadence::new(
            ScrollCapturePrefs {
                rate_mode: ScrollCaptureRateMode::Auto,
                manual_speed: ScrollCaptureSpeed::Standard,
                quality: ScrollCaptureQuality::Original,
                screenshot_export: ScreenshotExportOptions::default(),
            },
            600,
        );
        assert_eq!(cadence.current_ms, AUTO_BASE_MS);

        // Large jump (> 1/3 viewport) immediately speeds up to AUTO_MIN_MS.
        cadence.update(StitchOutcome::Appended { appended_rows: 220 });
        assert_eq!(cadence.current_ms, AUTO_MIN_MS);

        // Sustained idle backs off smoothly up to AUTO_MAX_MS.
        for _ in 0..10 {
            cadence.update(StitchOutcome::Unchanged);
        }
        assert_eq!(cadence.current_ms, AUTO_MAX_MS);

        // NoMatch snaps back to AUTO_MIN_MS immediately.
        cadence.update(StitchOutcome::NoMatch);
        assert_eq!(cadence.current_ms, AUTO_MIN_MS);
    }

    #[test]
    fn manual_cadence_locks_to_each_of_the_three_tiers() {
        for speed in ScrollCaptureSpeed::ALL {
            let mut cadence = PollCadence::new(
                ScrollCapturePrefs {
                    rate_mode: ScrollCaptureRateMode::Manual,
                    manual_speed: speed,
                    quality: ScrollCaptureQuality::Original,
                    screenshot_export: ScreenshotExportOptions::default(),
                },
                600,
            );
            assert_eq!(cadence.current_ms, speed.interval_ms());
            cadence.update(StitchOutcome::NoMatch);
            assert_eq!(cadence.current_ms, speed.interval_ms());
            for _ in 0..5 {
                cadence.update(StitchOutcome::Unchanged);
            }
            assert_eq!(cadence.current_ms, speed.interval_ms());
        }
    }

    #[test]
    fn finished_jpeg_has_valid_markers() {
        let mut stitcher = ScrollStitcher::new(32, 2.0).unwrap();
        let pixels: Vec<u8> = (0..32 * 64 * 4).map(|i| (i % 251) as u8).collect();
        stitcher
            .push_frame(schim_core::RgbaFrame::new(32, 64, 2.0, pixels).unwrap())
            .unwrap();
        let mut orig_jpeg = Vec::new();
        write_stitcher_to_jpeg(
            &stitcher,
            ScrollCaptureQuality::Original,
            &mut orig_jpeg,
            90,
        )
        .unwrap();
        assert!(orig_jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(orig_jpeg.ends_with(&[0xFF, 0xD9]));

        let mut compact_jpeg = Vec::new();
        write_stitcher_to_jpeg(
            &stitcher,
            ScrollCaptureQuality::Compact,
            &mut compact_jpeg,
            90,
        )
        .unwrap();
        assert!(compact_jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(compact_jpeg.ends_with(&[0xFF, 0xD9]));
        assert!(
            orig_jpeg.len() > compact_jpeg.len(),
            "Original JPEG ({}) should be larger than Compact ({})",
            orig_jpeg.len(),
            compact_jpeg.len()
        );
    }

    #[test]
    fn write_stitcher_to_file_handles_default_create_new_and_save_as_overwrite() {
        let mut stitcher = ScrollStitcher::new(32, 2.0).unwrap();
        let pixels: Vec<u8> = (0..32 * 64 * 4).map(|i| (i % 251) as u8).collect();
        stitcher
            .push_frame(schim_core::RgbaFrame::new(32, 64, 2.0, pixels).unwrap())
            .unwrap();

        let dir = std::env::temp_dir().join(format!(
            "schim_scroll_save_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let default_path = dir.join("default").join("Schim_long_1.png");
        let opts_png = ScreenshotExportOptions::new(ScreenshotFormat::Png, 90);

        // Default save creates missing parents and refuses to overwrite existing files.
        write_stitcher_to_file(
            &stitcher,
            ScrollCaptureQuality::Original,
            opts_png,
            &default_path,
            true,
        )
        .unwrap();
        assert!(
            fs::read(&default_path)
                .unwrap()
                .starts_with(b"\x89PNG\r\n\x1a\n")
        );
        assert!(
            write_stitcher_to_file(
                &stitcher,
                ScrollCaptureQuality::Original,
                opts_png,
                &default_path,
                true,
            )
            .is_err()
        );

        // Save As (create_new = false) overwrites a confirmed target and honors JPEG + quality.
        let save_as_path = ensure_screenshot_extension(
            &dir.join("custom").join("my_long_shot"),
            ScreenshotFormat::Jpeg,
        );
        assert_eq!(
            save_as_path.extension().and_then(|e| e.to_str()),
            Some("jpg")
        );
        let opts_jpg = ScreenshotExportOptions::new(ScreenshotFormat::Jpeg, 85);
        write_stitcher_to_file(
            &stitcher,
            ScrollCaptureQuality::Compact,
            opts_jpg,
            &save_as_path,
            false,
        )
        .unwrap();
        let first = fs::read(&save_as_path).unwrap();
        assert!(first.starts_with(&[0xFF, 0xD8]));
        write_stitcher_to_file(
            &stitcher,
            ScrollCaptureQuality::Original,
            opts_jpg,
            &save_as_path,
            false,
        )
        .unwrap();
        let second = fs::read(&save_as_path).unwrap();
        assert!(second.starts_with(&[0xFF, 0xD8]));
        assert!(second.len() > first.len());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_stitcher_overwrite_failure_preserves_existing_file_and_leaves_no_temp() {
        let mut stitcher = ScrollStitcher::new(32, 2.0).unwrap();
        let pixels: Vec<u8> = (0..32 * 64 * 4).map(|i| (i % 251) as u8).collect();
        stitcher
            .push_frame(schim_core::RgbaFrame::new(32, 64, 2.0, pixels).unwrap())
            .unwrap();

        let dir = std::env::temp_dir().join(format!(
            "schim_scroll_atomic_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let existing = dir.join("precious.jpg");
        fs::write(&existing, b"original-user-bytes").unwrap();

        // Trigger JPEG memory-limit failure while overwriting `existing` (create_new = false).
        let opts_jpg = ScreenshotExportOptions::new(ScreenshotFormat::Jpeg, 90);
        let err = write_stitcher_to_file_with_jpeg_limit(
            &stitcher,
            ScrollCaptureQuality::Original,
            opts_jpg,
            &existing,
            false,
            1024, // smaller than 32 * 64 * 3 = 6144 bytes
        )
        .expect_err("expected JPEG limit failure");
        assert!(err.contains("memory limit"));
        // Existing file MUST remain intact (neither truncated nor deleted).
        assert_eq!(fs::read(&existing).unwrap(), b"original-user-bytes");
        // No leftover temp files in directory.
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, vec!["precious.jpg"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scroll_capture_source_freeze_reaps_worker_and_preserves_stitcher_across_save_as_retries() {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_c = Arc::clone(&stop_flag);
        let exited = Arc::new(AtomicBool::new(false));
        let exited_c = Arc::clone(&exited);

        let worker = thread::spawn(move || {
            let mut stitcher = ScrollStitcher::new(16, 2.0).unwrap();
            let pixels: Vec<u8> = (0..16 * 32 * 4).map(|i| (i % 251) as u8).collect();
            stitcher
                .push_frame(schim_core::RgbaFrame::new(16, 32, 2.0, pixels).unwrap())
                .unwrap();
            while !stop_c.load(Ordering::Acquire) {
                thread::park_timeout(Duration::from_millis(50));
            }
            exited_c.store(true, Ordering::Release);
            stitcher
        });

        let mut source = ScrollCaptureSource::Running(worker);
        assert!(!source.is_frozen());

        assert!(source.pin(0, &stop_flag, |_| Ok(())).is_err());
        assert!(!stop_flag.load(Ordering::Acquire));
        assert!(!source.is_frozen());
        assert_eq!(
            source
                .pin(32, &stop_flag, |_| Err::<(), _>("surface".into()))
                .unwrap_err(),
            "surface"
        );
        assert!(source.is_frozen());
        // Frozen data remains valid until the owner drops the failed session.
        let first = source.freeze(&stop_flag).unwrap();
        assert!(source.is_frozen());
        assert!(exited.load(Ordering::Acquire));
        assert_eq!(first.total_height(), 32);

        // Simulated Save As cancel & retry reuses the same stitched buffer with zero data loss.
        let second = source.freeze(&stop_flag).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(second.total_height(), 32);

        // PendingScrollSaveAs fails cleanly on a directory target without losing the stitcher,
        // and a subsequent retry to a valid file succeeds.
        let dir = std::env::temp_dir().join(format!(
            "schim_scroll_retry_test_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let blocked_dir = dir.join("blocked.png");
        fs::create_dir_all(&blocked_dir).unwrap();
        let pending_fail = PendingScrollSaveAs {
            stitcher: Arc::clone(&second),
            scroll_quality: ScrollCaptureQuality::Original,
            screenshot_export: ScreenshotExportOptions::new(ScreenshotFormat::Png, 90),
            default_name: "long.png".into(),
        };
        assert!(pending_fail.finish_to_path(blocked_dir, None)().is_err());

        let pending_ok = PendingScrollSaveAs {
            stitcher: Arc::clone(&second),
            scroll_quality: ScrollCaptureQuality::Original,
            screenshot_export: ScreenshotExportOptions::new(ScreenshotFormat::Png, 90),
            default_name: "long.png".into(),
        };
        let target = dir.join("saved.png");
        let output = pending_ok.finish_to_path(target.clone(), None)().unwrap();
        assert!(matches!(output, crate::CaptureOutput::SavedAs(p) if p == target));
        assert!(fs::read(&target).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));

        let _ = fs::remove_dir_all(&dir);
    }
}
