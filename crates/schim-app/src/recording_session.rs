//! Floating invisible-to-capture Recording HUD and ScreenCaptureKit/GIF session controller.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use schim_core::{DisplayId, LogicalRect, MonitorInfo, PointF};
use schim_pal::platform::{RecordingFrame, configure_capture_overlay_window, default_recorder};
use schim_pal::{MediaRecorder, RecordingConfig, RecordingFormat};
use schim_render::{
    GpuContext, HudButtonKind, HudLayout, RecordingHudView, Scene, TextEngine, WindowSurface,
    draw_recording_hud, peniko,
};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, MouseButton};
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingHudOutcome {
    None,
    Redraw,
    StopRecording,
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
    pub frame: RecordingFrame,
    win_surface: WindowSurface<'static>,
    recorder: Option<Box<dyn MediaRecorder>>,
    format: RecordingFormat,
    scale_factor: f32,
    viewport_logical: (f32, f32),
    is_paused: bool,
    started_at: Instant,
    cursor_view: PointF,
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
        let (hud_x, hud_y) = if let Some(r) = region_local {
            let gx = monitor.logical_rect.x + r.x;
            let gy = if r.y >= hud_h + 12.0 {
                monitor.logical_rect.y + r.y - hud_h - 10.0
            } else {
                monitor.logical_rect.y + 16.0
            };
            (
                gx.clamp(
                    monitor.logical_rect.x + 8.0,
                    monitor.logical_rect.right() - hud_w - 8.0,
                ),
                gy,
            )
        } else {
            (
                monitor.logical_rect.x + (monitor.logical_rect.width - hud_w) * 0.5,
                monitor.logical_rect.y + 18.0,
            )
        };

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
        let _ = configure_capture_overlay_window(&*window, Some(hud_rect));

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
            win_surface,
            recorder: Some(recorder),
            format,
            scale_factor: monitor.scale_factor,
            viewport_logical: (hud_w as f32, hud_h as f32),
            is_paused: false,
            started_at: Instant::now(),
            cursor_view: PointF::new(0.0, 0.0),
            hud_layout: HudLayout::default(),
            ticker_stop,
            scene: Scene::new(),
        })
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
    }

    pub fn render(&mut self, gpu: &GpuContext, text_engine: &mut TextEngine) {
        let view = RecordingHudView {
            viewport_logical: self.viewport_logical,
            scale_factor: self.scale_factor,
            elapsed_secs: self.started_at.elapsed().as_secs(),
            format_label: match self.format {
                RecordingFormat::Mp4 => "MP4",
                RecordingFormat::Gif => "GIF",
            },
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
        move || {
            let summary = recorder.stop().map_err(|e| e.to_string())?;
            tracing::info!(
                duration_ms = summary.duration_ms,
                frames = summary.frame_count,
                "recording finalized"
            );
            Ok(crate::CaptureOutput::File(summary.output_path))
        }
    }
}

impl Drop for RecordingSession {
    fn drop(&mut self) {
        self.ticker_stop.store(true, Ordering::SeqCst);
    }
}
