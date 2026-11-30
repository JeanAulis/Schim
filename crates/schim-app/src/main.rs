//! Schim macOS menubar agent, instant screenshot overlay, and diagnostic self-test runner.

mod capture_session;
mod config;

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::Arc;

use capture_session::{CaptureSession, SessionAction};
use config::AppConfig;
use schim_core::{
    AnnotationNode, ArrowStyle, ColorRgba, FilterRegion, PhysicalRect, PointF, RectF,
    SchimDocument, StrokeFillStyle, TextStyle,
};
use schim_gif::{GifConfig, GifEncoder};
use schim_pal::macos::{
    configure_capture_overlay_window, has_screen_capture_permission,
    open_screen_recording_settings, MacGlobalHotkeys, MacScreenCapturer, MacStatusBar,
};
use schim_pal::{PalError, ScreenCapturer, SystemAction};
use schim_render::{export_document_png, FilterPipelineCache, GpuContext, TextEngine};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
use winit::window::{Window, WindowId};

#[derive(Debug, Clone)]
enum AppUserEvent {
    Action(SystemAction),
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        return match run_self_test() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("SCHIM SELF-TEST FAILED: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let immediate_capture = args.iter().any(|a| a == "--capture");
    let config = AppConfig::load_or_default();

    let event_loop = EventLoop::<AppUserEvent>::with_user_event()
        .with_activation_policy(ActivationPolicy::Accessory)
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(true)
        .build()
        .expect("failed to build winit macOS event loop");
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    let mut app = SchimApp::new(config, proxy, immediate_capture);
    if let Err(e) = event_loop.run_app(&mut app) {
        tracing::error!(error = %e, "event loop exited with error");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

struct SchimApp {
    config: AppConfig,
    proxy: EventLoopProxy<AppUserEvent>,
    immediate_capture: bool,
    gpu: Option<Arc<GpuContext>>,
    filters: Option<FilterPipelineCache>,
    text_engine: TextEngine,
    tray: Option<MacStatusBar>,
    hotkeys: Option<MacGlobalHotkeys>,
    capturer: MacScreenCapturer,
    sessions: HashMap<WindowId, CaptureSession>,
    next_doc_id: u64,
}

impl SchimApp {
    fn new(
        config: AppConfig,
        proxy: EventLoopProxy<AppUserEvent>,
        immediate_capture: bool,
    ) -> Self {
        Self {
            config,
            proxy,
            immediate_capture,
            gpu: None,
            filters: None,
            text_engine: TextEngine::new(),
            tray: None,
            hotkeys: None,
            capturer: MacScreenCapturer::new(),
            sessions: HashMap::new(),
            next_doc_id: 1,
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

    fn start_capture_session(&mut self, event_loop: &ActiveEventLoop) {
        if !self.sessions.is_empty() {
            return;
        }
        let gpu = match self.ensure_gpu() {
            Ok(g) => g,
            Err(e) => {
                tracing::error!(error = %e, "failed to initialize Metal GPU context");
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

        let captured = match self.capturer.capture_all_displays() {
            Ok(frames) => frames,
            Err(PalError::PermissionDenied("Screen Recording")) => {
                tracing::warn!("Screen Recording TCC permission not granted; opening System Settings");
                open_screen_recording_settings();
                return;
            }
            Err(e) => {
                tracing::error!(error = %e, "ScreenCaptureKit capture failed");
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
                tracing::error!(error = %e, "failed to configure AppKit overlay panel");
            }

            let doc_id = self.next_doc_id;
            self.next_doc_id += 1;

            match CaptureSession::new(
                &gpu,
                doc_id,
                monitor,
                Arc::clone(&window),
                item.frame,
                &windows,
                self.config.default_color,
                self.config.stroke_width,
                self.config.color_format,
                self.config.save_directory.clone(),
            ) {
                Ok(session) => {
                    let wid = window.id();
                    window.request_redraw();
                    self.sessions.insert(wid, session);
                }
                Err(e) => {
                    tracing::error!(error = %e, "failed to create CaptureSession");
                }
            }
        }
    }

    fn close_all_sessions(&mut self) {
        self.sessions.clear();
        if let Some(filters) = &mut self.filters {
            filters.clear();
        }
    }
}

impl ApplicationHandler<AppUserEvent> for SchimApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.tray.is_none() {
            let p = self.proxy.clone();
            match MacStatusBar::new(move |act| {
                let _ = p.send_event(AppUserEvent::Action(act));
            }) {
                Ok(tray) => self.tray = Some(tray),
                Err(e) => tracing::error!(error = %e, "failed to create menubar tray"),
            }
        }

        if self.hotkeys.is_none() {
            let p = self.proxy.clone();
            match MacGlobalHotkeys::register(move |act| {
                let _ = p.send_event(AppUserEvent::Action(act));
            }) {
                Ok(hk) => self.hotkeys = Some(hk),
                Err(e) => tracing::error!(error = %e, "failed to register global hotkeys"),
            }
        }

        if self.immediate_capture {
            self.immediate_capture = false;
            self.start_capture_session(event_loop);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppUserEvent) {
        match event {
            AppUserEvent::Action(SystemAction::StartCapture) => {
                self.start_capture_session(event_loop);
            }
            AppUserEvent::Action(SystemAction::StartOcrCapture) => {
                tracing::info!("OCR capture trigger queued for Checkpoint 2 (Phase 3)");
            }
            AppUserEvent::Action(SystemAction::StartRecording) => {
                tracing::info!("Hardware screen recording queued for Checkpoint 2 (Phase 4)");
            }
            AppUserEvent::Action(SystemAction::OpenPreferencesHint) => {
                if !has_screen_capture_permission() {
                    open_screen_recording_settings();
                } else {
                    tracing::info!("Screen Recording permission is granted (hotkey: Cmd+Shift+A)");
                }
            }
            AppUserEvent::Action(SystemAction::Quit) => {
                self.close_all_sessions();
                self.config.save_best_effort();
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(gpu) = self.gpu.as_ref().map(Arc::clone) else {
            return;
        };
        let Some(filters) = self.filters.as_mut() else {
            return;
        };

        let mut action = SessionAction::None;

        if let Some(session) = self.sessions.get_mut(&window_id) {
            match event {
                WindowEvent::RedrawRequested => {
                    session.render(&gpu, filters, &mut self.text_engine);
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
                WindowEvent::MouseInput { state, button, .. } => {
                    action = session.on_mouse_input(
                        state,
                        button,
                        &gpu,
                        filters,
                        &mut self.text_engine,
                    );
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    action = session.on_key_input(
                        &event.logical_key,
                        event.state,
                        &gpu,
                        filters,
                        &mut self.text_engine,
                    );
                }
                WindowEvent::CloseRequested => {
                    action = SessionAction::CloseAll;
                }
                _ => {}
            }
        }

        match action {
            SessionAction::None => {}
            SessionAction::Redraw => {
                if let Some(s) = self.sessions.get(&window_id) {
                    s.window.request_redraw();
                }
            }
            SessionAction::CloseAll => {
                self.close_all_sessions();
            }
        }
    }
}

/// Non-interactive diagnostic verification invoked via `schim-app --self-test`.
fn run_self_test() -> Result<(), String> {
    let gpu = GpuContext::global().map_err(|e| e.to_string())?;
    let mut filters = FilterPipelineCache::new(Arc::clone(&gpu));
    let mut text_engine = TextEngine::new();

    let capturer = MacScreenCapturer::new();
    let topology = capturer.displays().map_err(|e| e.to_string())?;
    let windows = capturer.window_hierarchy().map_err(|e| e.to_string())?;
    let has_tcc = has_screen_capture_permission();

    let (capture_source, test_frame) = if has_tcc {
        match capturer.capture_all_displays() {
            Ok(mut frames) if !frames.is_empty() => {
                ("ScreenCaptureKit (live)", frames.remove(0).frame)
            }
            _ => (
                "synthetic-fallback",
                MacScreenCapturer::synthetic_diagnostic_frame(640, 400, 2.0),
            ),
        }
    } else {
        (
            "synthetic (TCC Screen Recording ungranted in CLI)",
            MacScreenCapturer::synthetic_diagnostic_frame(640, 400, 2.0),
        )
    };

    let crop_w = test_frame.width.min(480);
    let crop_h = test_frame.height.min(320);
    let mut doc = SchimDocument::new(
        1,
        Arc::clone(&test_frame),
        PhysicalRect::new(0, 0, crop_w, crop_h),
    );
    doc.add_node(AnnotationNode::Rect {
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
    doc.add_node(AnnotationNode::Text {
        id: 0,
        origin: PointF::new(24.0, 40.0),
        content: "Schim 测试文本".into(),
        font: TextStyle {
            font_size: 18.0,
            color: ColorRgba::WHITE,
            ..Default::default()
        },
        box_width: None,
    });

    let png_bytes = export_document_png(&gpu, &mut filters, &mut text_engine, &mut doc)
        .map_err(|e| e.to_string())?;
    let compressed_bytes = doc.compress_base_frame().map_err(|e| e.to_string())?;
    doc.ensure_base_frame().map_err(|e| e.to_string())?;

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

    let primary = topology.primary_monitor();
    println!(
        "Schim self-test OK:\n  adapter: {}\n  displays: {} (primary: {})\n  visible_windows: {}\n  capture_path: {}\n  exported_png_bytes: {}\n  qoi_lz4_compressed_bytes: {}\n  gif_probe_bytes: {}",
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
        gif_buf.len()
    );
    Ok(())
}
