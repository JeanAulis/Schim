//! Floating invisible-to-capture Recording HUD, completion bar, and ScreenCaptureKit/GIF session controller.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::floating::{Appearance, Panel, panel_origin};
use schim_core::recording::{RecordingClipboardState, recording_done_hud_origin};
use schim_core::{DisplayId, LogicalRect, MonitorInfo, PointF};
use schim_pal::platform::{
    RecordingFrame, configure_recording_done_hud, default_clipboard, default_recorder,
    open_file_in_default_app,
};
use schim_pal::{MediaRecorder, RecordingConfig, RecordingFormat};
use schim_render::{
    GpuContext, HudButtonKind, HudLayout, RECORDING_DONE_HUD_HEIGHT, RECORDING_DONE_HUD_WIDTH,
    RecordingDoneButtonKind, RecordingDoneHudLayout, RecordingDoneHudView, RecordingHudView, Scene,
    TextEngine, WindowSurface, draw_recording_done_hud, draw_recording_hud, peniko,
};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::Window;

const DONE_HUD_LIFETIME: Duration = Duration::from_secs(6);
const DONE_HUD_LEAVE_LIFETIME: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingHudOutcome {
    None,
    Redraw,
    StopRecording,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingDoneOutcome {
    None,
    Redraw,
    Dismiss,
}

/// Anchor saved from the active recording HUD so the completion pill opens in place.
#[derive(Debug, Clone, Copy)]
pub struct RecordingHudAnchor {
    pub origin: (f64, f64),
    pub monitor_rect: LogicalRect,
    pub scale_factor: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct RecordingPrefs {
    pub mp4: schim_core::recording::Mp4Settings,
    pub mp4_fps: u32,
    pub gif_fps: u32,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
}

/// Active screen recording controller + floating HUD excluded from OS capture.
pub struct RecordingSession {
    pub window: Arc<Window>,
    appearance: Appearance,
    pub frame: RecordingFrame,
    win_surface: WindowSurface<'static>,
    recorder: Option<Box<dyn MediaRecorder>>,
    format: RecordingFormat,
    scale_factor: f32,
    hud_origin: (f64, f64),
    monitor_rect: LogicalRect,
    viewport_logical: (f32, f32),
    is_paused: bool,
    started_at: Instant,
    cursor_view: PointF,
    hovered_button: Option<HudButtonKind>,
    hud_layout: HudLayout,
    ticker_stop: Arc<AtomicBool>,
    scene: Scene,
}

impl RecordingSession {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        event_loop: &ActiveEventLoop,
        gpu: &GpuContext,
        monitor: &MonitorInfo,
        region_local: Option<LogicalRect>,
        format: RecordingFormat,
        save_dir: PathBuf,
        prefs: RecordingPrefs,
        on_tick: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let ext = match format {
            RecordingFormat::Mp4 => "mp4",
            RecordingFormat::Gif => "gif",
        };
        let output_path = save_dir.join(format!("Schim_{ts}.{ext}"));

        let hud_w = if format == RecordingFormat::Gif {
            280.0
        } else {
            226.0
        };
        let hud_h = 40.0;
        let screen = monitor.logical_rect;
        let region = region_local.map_or(screen, |r| {
            LogicalRect::new(screen.x + r.x, screen.y + r.y, r.width, r.height)
        });
        let (hud_x, hud_y) = panel_origin(Panel::Recording, screen, region, (hud_w, hud_h));

        let attrs = Window::default_attributes()
            .with_title("Schim Recording HUD")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_visible(true)
            .with_inner_size(LogicalSize::new(hud_w, hud_h))
            .with_position(LogicalPosition::new(hud_x, hud_y));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("failed to create HUD window: {e}"))?,
        );
        let hud_rect = LogicalRect::new(hud_x, hud_y, hud_w, hud_h);
        #[cfg(windows)]
        configure_recording_done_hud(&*window, hud_rect).map_err(|e| e.to_string())?;
        #[cfg(not(windows))]
        let _ = schim_pal::platform::configure_capture_overlay_window(&*window, Some(hud_rect));

        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        let mut recorder: Box<dyn MediaRecorder> = default_recorder();
        let cfg = RecordingConfig {
            display_id: DisplayId(monitor.id.0),
            region_logical: region_local,
            format,
            output_path: output_path.clone(),
            mp4: prefs.mp4,
            fps: if format == RecordingFormat::Gif {
                prefs.gif_fps
            } else {
                prefs.mp4_fps
            },
            capture_system_audio: format == RecordingFormat::Mp4 && prefs.capture_system_audio,
            capture_microphone: format == RecordingFormat::Mp4 && prefs.capture_microphone,
            excluded_window_ids: Vec::new(),
        };
        let frame =
            RecordingFrame::open(cfg.display_id, region_local).map_err(|e| e.to_string())?;
        recorder.start(cfg).map_err(|e| e.to_string())?;

        let ticker_stop = Arc::new(AtomicBool::new(false));
        let stop_c = Arc::clone(&ticker_stop);
        thread::spawn(move || {
            while !stop_c.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(500));
                if !stop_c.load(Ordering::SeqCst) {
                    on_tick();
                }
            }
        });

        window.request_redraw();
        Ok(Self {
            window,
            frame,
            appearance: Appearance::default(),
            win_surface,
            recorder: Some(recorder),
            format,
            scale_factor: monitor.scale_factor,
            hud_origin: (hud_x, hud_y),
            monitor_rect: monitor.logical_rect,
            viewport_logical: (hud_w as f32, hud_h as f32),
            is_paused: false,
            started_at: Instant::now(),
            cursor_view: PointF::new(0.0, 0.0),
            hovered_button: None,
            hud_layout: HudLayout::default(),
            ticker_stop,
            scene: Scene::new(),
        })
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        self.scale_factor = self.window.scale_factor().max(1.) as f32;
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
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
        let view = RecordingHudView {
            hovered_button: self.hovered_button,
            viewport_logical: self.viewport_logical,
            dark: self.appearance.dark(theme, &self.window),
            scale_factor: self.scale_factor,
            elapsed_secs: self.started_at.elapsed().as_secs(),
            format_label: format_label(self.format),
            is_paused: self.is_paused,
            supports_pause: self.format == RecordingFormat::Gif,
        };
        self.hud_layout = draw_recording_hud(&mut self.scene, &view, text_engine);
        if let Err(e) = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            peniko::Color::TRANSPARENT,
            None,
        ) {
            tracing::error!(error = %e, "HUD render failed");
        }
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) {
        let s = f64::from(self.scale_factor.max(0.1));
        self.cursor_view = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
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

    pub fn on_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
    ) -> RecordingHudOutcome {
        if button != MouseButton::Left || state != ElementState::Pressed {
            return RecordingHudOutcome::None;
        }
        match self.hud_layout.hit_test(self.cursor_view) {
            Some(HudButtonKind::Stop) => RecordingHudOutcome::StopRecording,
            Some(HudButtonKind::PauseResume) => {
                if let Some(rec) = &mut self.recorder {
                    let res = if self.is_paused {
                        rec.resume()
                    } else {
                        rec.pause()
                    };
                    if res.is_ok() {
                        self.is_paused = !self.is_paused;
                        self.frame.set_paused(self.is_paused);
                        return RecordingHudOutcome::Redraw;
                    }
                }
                RecordingHudOutcome::None
            }
            None => {
                let _ = self.window.drag_window();
                RecordingHudOutcome::None
            }
        }
    }

    pub fn finish(mut self) -> impl FnOnce() -> Result<crate::CaptureOutput, String> {
        self.ticker_stop.store(true, Ordering::Release);
        let recorder = self.recorder.take().expect("active recorder");
        let format = self.format;
        let current_origin = self
            .window
            .outer_position()
            .ok()
            .map(|p| {
                let lp: LogicalPosition<f64> = p.to_logical(self.window.scale_factor().max(0.1));
                (lp.x, lp.y)
            })
            .unwrap_or(self.hud_origin);
        let anchor = RecordingHudAnchor {
            origin: current_origin,
            monitor_rect: self.monitor_rect,
            scale_factor: self.scale_factor,
        };
        move || {
            let summary = recorder.stop().map_err(|e| e.to_string())?;
            tracing::info!(
                duration_ms = summary.duration_ms,
                frames = summary.frame_count,
                "recording finalized"
            );
            Ok(crate::CaptureOutput::Recording {
                path: summary.output_path,
                format,
                hud_anchor: Some(anchor),
            })
        }
    }
}

impl Drop for RecordingSession {
    fn drop(&mut self) {
        self.ticker_stop.store(true, Ordering::SeqCst);
    }
}

/// Compact non-activating floating bar shown briefly after a recording finishes,
/// allowing zero-copy file URL copy/re-copy or opening the saved file without holding media bytes.
pub struct RecordingDoneHud {
    pub window: Arc<Window>,
    appearance: Appearance,
    win_surface: WindowSurface<'static>,
    path: PathBuf,
    format: RecordingFormat,
    state: RecordingClipboardState,
    scale_factor: f32,
    viewport_logical: (f32, f32),
    cursor_view: PointF,
    hovered_button: Option<RecordingDoneButtonKind>,
    layout: RecordingDoneHudLayout,
    expires_at: Option<Instant>,
    scene: Scene,
}

impl RecordingDoneHud {
    pub fn open(
        event_loop: &ActiveEventLoop,
        gpu: &GpuContext,
        path: PathBuf,
        format: RecordingFormat,
        state: RecordingClipboardState,
        anchor: RecordingHudAnchor,
    ) -> Result<Self, String> {
        let hud_w = f64::from(RECORDING_DONE_HUD_WIDTH);
        let hud_h = f64::from(RECORDING_DONE_HUD_HEIGHT);
        let (hud_x, hud_y) =
            recording_done_hud_origin(anchor.origin, (hud_w, hud_h), anchor.monitor_rect);

        let attrs = Window::default_attributes()
            .with_title("Schim Recording Saved")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_active(false)
            .with_visible(false)
            .with_inner_size(LogicalSize::new(hud_w, hud_h))
            .with_position(LogicalPosition::new(hud_x, hud_y));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("failed to create recording completion HUD: {e}"))?,
        );
        let hud_rect = LogicalRect::new(hud_x, hud_y, hud_w, hud_h);
        configure_recording_done_hud(&*window, hud_rect)
            .map_err(|e| format!("failed to configure recording completion HUD: {e}"))?;
        window.set_visible(true);

        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        window.request_redraw();
        Ok(Self {
            window,
            appearance: Appearance::default(),
            win_surface,
            path,
            format,
            state,
            scale_factor: anchor.scale_factor,
            viewport_logical: (RECORDING_DONE_HUD_WIDTH, RECORDING_DONE_HUD_HEIGHT),
            cursor_view: PointF::new(0.0, 0.0),
            hovered_button: None,
            layout: RecordingDoneHudLayout::default(),
            expires_at: Some(Instant::now() + DONE_HUD_LIFETIME),
            scene: Scene::new(),
        })
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        self.scale_factor = self.window.scale_factor().max(1.0) as f32;
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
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
        let view = RecordingDoneHudView {
            viewport_logical: self.viewport_logical,
            dark: self.appearance.dark(theme, &self.window),
            scale_factor: self.scale_factor,
            format_label: format_label(self.format),
            state: self.state,
            hovered_button: self.hovered_button,
        };
        self.layout = draw_recording_done_hud(&mut self.scene, &view, text_engine);
        if let Err(e) = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            peniko::Color::TRANSPARENT,
            None,
        ) {
            tracing::error!(error = %e, "recording completion HUD render failed");
        }
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> RecordingDoneOutcome {
        let s = f64::from(self.scale_factor.max(0.1));
        self.cursor_view = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
        // Pause auto-dismiss while the user is hovering the bar.
        self.expires_at = None;
        let hovered = self.layout.hit_test(self.cursor_view);
        if hovered != self.hovered_button {
            self.hovered_button = hovered;
            RecordingDoneOutcome::Redraw
        } else {
            RecordingDoneOutcome::None
        }
    }

    pub fn on_cursor_left(&mut self) -> RecordingDoneOutcome {
        self.expires_at = Some(Instant::now() + DONE_HUD_LEAVE_LIFETIME);
        if self.hovered_button.take().is_some() {
            RecordingDoneOutcome::Redraw
        } else {
            RecordingDoneOutcome::None
        }
    }

    pub fn on_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
    ) -> RecordingDoneOutcome {
        if button != MouseButton::Left || state != ElementState::Pressed {
            return RecordingDoneOutcome::None;
        }
        match self.layout.hit_test(self.cursor_view) {
            Some(RecordingDoneButtonKind::Copy) => {
                match default_clipboard().copy_file_url(&self.path) {
                    Ok(()) => {
                        tracing::info!(path = %self.path.display(), "copied recording file URL to clipboard");
                        self.state = RecordingClipboardState::Copied;
                    }
                    Err(e) => {
                        tracing::error!(error = %e, path = %self.path.display(), "could not copy recording file URL");
                        self.state = RecordingClipboardState::CopyFailed;
                    }
                }
                RecordingDoneOutcome::Redraw
            }
            Some(RecordingDoneButtonKind::Open) => {
                open_file_in_default_app(&self.path);
                RecordingDoneOutcome::Dismiss
            }
            Some(RecordingDoneButtonKind::Dismiss) => RecordingDoneOutcome::Dismiss,
            None => {
                let _ = self.window.drag_window();
                RecordingDoneOutcome::None
            }
        }
    }

    pub fn on_key_input(&self, event: &KeyEvent) -> RecordingDoneOutcome {
        if event.state == ElementState::Pressed
            && matches!(event.physical_key, PhysicalKey::Code(KeyCode::Escape))
        {
            RecordingDoneOutcome::Dismiss
        } else {
            RecordingDoneOutcome::None
        }
    }

    /// Returns `Ok(Some(deadline))` if waiting to auto-dismiss, `Ok(None)` if paused on hover,
    /// or `Err(())` when expired and ready to close.
    pub fn poll_dismiss(&self, now: Instant) -> Result<Option<Instant>, ()> {
        match self.expires_at {
            Some(at) if now >= at => Err(()),
            other => Ok(other),
        }
    }
}

fn format_label(format: RecordingFormat) -> &'static str {
    match format {
        RecordingFormat::Mp4 => "MP4",
        RecordingFormat::Gif => "GIF",
    }
}
