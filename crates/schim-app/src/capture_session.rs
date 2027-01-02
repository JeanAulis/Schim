//! Capture overlay state machine: window snapping, 11x11 loupe, vector editing,
//! Live-Text OCR selection, Pin handoff, and Screen Recording launch.

mod window_snap;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use schim_core::{
    AnnotationNode, AutoSaveCaptureKind, ClickButton, ClickTracker, ColorFormat, ColorRgba,
    ControlHandleKind, DOUBLE_CLICK_SLOP, FilterMode, HotkeyBinding, LogicalRect, MonitorInfo,
    MouseGesture, NodeId, PhysicalRect, PointF, RectF, RgbaFrame, SchimDocument,
    ScreenshotExportOptions, ScreenshotSaveKind, ShortcutConfig, ShortcutKey, ShortcutSlot,
    TextStyle, ToolKind, ToolStrokeWidths, WheelStepAccumulator, WindowRectInfo,
    annotation::{drag_rect_handle, hit_test_rect_resize},
    default_screenshot_filename,
};
use schim_pal::RecordingFormat;
use schim_pal::platform::{default_clipboard, double_click_interval};
use schim_render::{
    BaseLayer, CaptureOverlayView, FilterPipelineCache, GpuContext, Scene, TextEngine,
    ToolbarButtonKind, ToolbarLayout, WindowSurface, draw_capture_overlay, export_document_rgba,
    export_document_screenshot, peniko,
};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window};

/// Grab distance (logical px) from a confirmed selection's edge that starts a resize.
const SELECTION_EDGE_GRAB: f32 = 8.0;
/// Grab distance (logical px) around a selection corner; corners win over edges.
const SELECTION_CORNER_GRAB: f32 = 12.0;
/// How long the floating thickness pill remains visible next to the cursor after wheel changes.
const STROKE_HUD_DURATION: Duration = Duration::from_millis(900);

use crate::auto_save::{AutoSaveJob, AutoSavePayload, save_manual_and_build_auto_save_job};
use crate::editor_helpers::{
    ActiveImeEdit, commit_ime_edit, create_initial_node, open_ime_overlay, update_drawing_node,
};
use crate::hover_tooltip::{HoverTooltip, TooltipPoll};
use crate::ocr_job::{OcrDone, OcrPending, OcrRequest};
use crate::settings_window::{key_event_to_binding, shortcut_modifiers};
use crate::toolbar_input::{Navigation, ToolbarInput};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureIntent {
    Standard,
    QuickOcr,
    Translate,
    StartRecording(RecordingFormat),
}

pub enum SessionAction {
    None,
    Redraw,
    CloseAll,
    PinDocument {
        monitor: MonitorInfo,
        doc: Box<SchimDocument>,
    },
    BeginRecording {
        monitor: MonitorInfo,
        region_local: LogicalRect,
        format: RecordingFormat,
    },
    BeginScrollCapture {
        monitor: MonitorInfo,
        region_local: LogicalRect,
    },
    SaveAs {
        bytes: Vec<u8>,
        default_name: String,
        export: ScreenshotExportOptions,
    },
    SaveAsFailed(String),
}

#[cfg(target_os = "macos")]
impl SessionAction {
    /// A scheduled recording leaves time for the user to work in the source
    /// app. The other handoffs immediately create a new Schim window.
    pub(crate) fn transfers_focus(&self, record_delay: u8) -> bool {
        match self {
            Self::PinDocument { .. } | Self::BeginScrollCapture { .. } => true,
            Self::BeginRecording { .. } => record_delay == 0,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
enum DragMode {
    None,
    Selecting {
        anchor: PointF,
    },
    ResizingSelection {
        handle: ControlHandleKind,
    },
    MovingSelection {
        last: PointF,
        before_crop: RectF,
    },
    OcrSelecting {
        anchor: PointF,
    },
    DrawingNode {
        node_id: NodeId,
        anchor: PointF,
    },
    DraggingHandle {
        node_id: NodeId,
        handle: ControlHandleKind,
        before: AnnotationNode,
    },
    MovingNode {
        node_id: NodeId,
        last: PointF,
        before: AnnotationNode,
    },
}

/// What a right press may undo on a confirmed selection (see `right_click_restore`).
#[derive(Debug, Clone, Copy)]
struct SelectionSnapshot {
    selection_rect: Option<RectF>,
    selected_node: Option<NodeId>,
}

/// Interactive capture & secondary-editing session bound to one display overlay window.
pub struct CaptureSession {
    pub monitor: MonitorInfo,
    pub window: Arc<Window>,
    win_surface: WindowSurface<'static>,
    intent: CaptureIntent,
    tr: crate::translation_ui::Overlay,
    doc: SchimDocument,
    /// CPU pixels, shared with `doc` (no copy): read by the loupe, colour picker and OCR.
    base_frame: Arc<RgbaFrame>,
    /// The same screenshot on the GPU, composited under the vello overlay every frame.
    base_layer: BaseLayer,
    capture_id: u64,
    windows_local: Vec<WindowRectInfo>,

    selection_rect: Option<RectF>,
    selection_confirmed: bool,
    hovered_window: Option<usize>,

    active_tool: ToolKind,
    filter_mode: FilterMode,
    active_color: ColorRgba,
    stroke_widths: ToolStrokeWidths,
    wheel_accum: WheelStepAccumulator,
    stroke_hud_until: Option<Instant>,
    color_format: ColorFormat,
    ocr_accurate: bool,
    cursor_logical: PointF,
    toolbar_layout: ToolbarLayout,
    toolbar_input: ToolbarInput,
    drag_mode: DragMode,
    ime_edit: Option<ActiveImeEdit>,
    ocr_mode: bool,
    ocr_selected_rects: Vec<RectF>,
    /// Recognition running in the background for this window's OCR mode.
    scan: Option<crate::barcode::Scan>,
    quick_error: Option<&'static str>,
    ocr_pending: OcrPending,
    /// Recognition to start; the app takes it after each event (see `take_ocr_request`).
    ocr_request: Option<OcrRequest>,
    modifiers: ModifiersState,
    /// Double-click recognition for left (text editing, bound gestures) and right presses.
    clicks: ClickTracker,
    /// Selection state from just before a right press undid it, so the second press of a
    /// right double-click bound to an action can put it back and run the action instead.
    right_click_restore: Option<SelectionSnapshot>,
    save_dir: PathBuf,
    screenshot_export: ScreenshotExportOptions,
    auto_save_enabled: bool,
    auto_save_job: Option<AutoSaveJob>,
    shortcuts: ShortcutConfig,
    scene: Scene,
    /// Cursor icon last applied to the window, to skip redundant `set_cursor` calls.
    cursor_icon: CursorIcon,
    preview: Option<schim_pal::platform::FreezeLayer>,
    pub next_retry: Option<Instant>,
    retries: u8,
    first_render: Option<(schim_pal::CaptureTrace, u64)>,
    tooltip: HoverTooltip<ToolbarButtonKind>,
}

impl CaptureSession {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gpu: &GpuContext,
        doc_id: u64,
        trace: schim_pal::CaptureTrace,
        intent: CaptureIntent,
        monitor: MonitorInfo,
        window: Arc<Window>,
        frame: Arc<RgbaFrame>,
        all_windows: &[WindowRectInfo],
        initial_cursor: Option<PointF>,
        default_color: ColorRgba,
        stroke_width: f32,
        color_format: ColorFormat,
        ocr_accurate: bool,
        save_dir: PathBuf,
        screenshot_export: ScreenshotExportOptions,
        auto_save_enabled: bool,
        shortcuts: ShortcutConfig,
    ) -> Result<Self, String> {
        let begin = trace.elapsed_us();
        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        let surface = trace.elapsed_us();
        let full_crop = PhysicalRect::new(0, 0, frame.width, frame.height);
        let doc = SchimDocument::new(doc_id, Arc::clone(&frame), full_crop);
        let upload = trace.elapsed_us();
        let base_layer = BaseLayer::from_frame(gpu, &frame);
        let uploaded = trace.elapsed_us();

        let windows_local = window_snap::clip(all_windows, monitor.logical_rect);
        let hovered_window = initial_cursor.and_then(|pt| window_snap::hit(&windows_local, pt));

        if initial_cursor.is_some() {
            tracing::debug!(
                capture = trace.id,
                display = monitor.id.0,
                candidates = windows_local.len(),
                hit = hovered_window.is_some(),
                "initial window preview"
            );
        }
        let mut session = Self {
            monitor,
            window,
            win_surface,
            tr: Default::default(),
            intent,
            doc,
            base_frame: frame,
            base_layer,
            capture_id: trace.id,
            windows_local,
            selection_rect: None,
            selection_confirmed: false,
            hovered_window,
            active_tool: ToolKind::Select,
            filter_mode: FilterMode::default(),
            active_color: default_color,
            stroke_widths: ToolStrokeWidths::new(stroke_width),
            wheel_accum: WheelStepAccumulator::default(),
            stroke_hud_until: None,
            color_format,
            ocr_accurate,
            cursor_logical: initial_cursor.unwrap_or_default(),
            toolbar_layout: ToolbarLayout::default(),
            toolbar_input: ToolbarInput::default(),
            drag_mode: DragMode::None,
            ime_edit: None,
            ocr_mode: false,
            ocr_selected_rects: Vec::new(),
            scan: None,
            quick_error: None,
            ocr_pending: OcrPending::default(),
            ocr_request: None,
            modifiers: ModifiersState::empty(),
            clicks: ClickTracker::new(double_click_interval(), DOUBLE_CLICK_SLOP),
            right_click_restore: None,
            save_dir,
            screenshot_export,
            auto_save_enabled,
            auto_save_job: None,
            shortcuts,
            scene: Scene::new(),
            cursor_icon: CursorIcon::Default,
            preview: None,
            next_retry: None,
            retries: 0,
            first_render: None,
            tooltip: HoverTooltip::default(),
        };
        let ready = trace.elapsed_us();
        session.first_render = Some((trace, ready));
        tracing::debug!(
            capture = trace.id,
            display = session.monitor.id.0,
            start_us = begin,
            surface_us = surface - begin,
            doc_us = upload - surface,
            upload_us = uploaded - upload,
            session_us = ready - uploaded,
            ready_at_us = ready,
            "capture surface setup"
        );
        Ok(session)
    }

    pub fn with_preview(mut self, layer: Option<schim_pal::platform::FreezeLayer>) -> Self {
        self.preview = layer;
        self
    }

    pub fn set_runtime_prefs(
        &mut self,
        color_format: ColorFormat,
        ocr_accurate: bool,
        save_dir: PathBuf,
        screenshot_export: ScreenshotExportOptions,
        auto_save_enabled: bool,
        shortcuts: ShortcutConfig,
    ) {
        self.color_format = color_format;
        self.ocr_accurate = ocr_accurate;
        self.save_dir = save_dir;
        self.screenshot_export = screenshot_export;
        self.auto_save_enabled = auto_save_enabled;
        self.shortcuts = shortcuts;
    }

    pub fn take_auto_save_job(&mut self) -> Option<AutoSaveJob> {
        self.auto_save_job.take()
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
    }

    pub fn refresh_controls(&self) {
        if self.selection_confirmed {
            self.window.request_redraw();
        }
    }

    pub fn on_theme_changed(&mut self, theme: winit::window::Theme) {
        self.toolbar_input.appearance.changed(theme);
        self.refresh_controls();
    }

    pub fn render(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        engine: &mut Option<TextEngine>,
        theme: schim_core::ThemeMode,
    ) {
        self.tr.poll(&mut self.doc);
        let now = || self.first_render.map_or(0, |(trace, _)| trace.elapsed_us());
        let redraw = now();
        let text_engine = engine.get_or_insert_with(TextEngine::new);
        let text_ready = now();
        let resolved_filters = match filters.prepare_for_document(&self.doc, &self.base_layer) {
            Ok(f) => f,
            Err(e) => {
                tracing::error!(error = %e, "failed to prepare GPU filter brushes");
                Default::default()
            }
        };

        let filters_ready = now();
        let show_loupe = !self.selection_confirmed
            || matches!(
                self.drag_mode,
                DragMode::Selecting { .. } | DragMode::ResizingSelection { .. }
            );
        let hidden_text_node = self.ime_edit.as_ref().and_then(|e| e.editing_node_id);

        let view = CaptureOverlayView {
            viewport_logical: (
                self.monitor.logical_rect.width as f32,
                self.monitor.logical_rect.height as f32,
            ),
            scale_factor: self.monitor.scale_factor,
            doc: &self.doc,
            base_frame: &self.base_frame,
            filters: &resolved_filters,
            selection_rect: self.selection_rect,
            selection_confirmed: self.selection_confirmed && !self.quick_ocr_busy(),
            hovered_window: self.hovered_window.map(|i| &self.windows_local[i]),
            active_tool: self.active_tool,
            filter_mode: self.filter_mode,
            active_color: self.active_color,
            stroke_width: self.active_stroke_width(),
            cursor_logical: self.cursor_logical,
            color_format: self.color_format,
            show_loupe,
            hidden_text_node,
            ocr_mode: self.ocr_mode,
            ocr_selected_rects: &self.ocr_selected_rects,
            toolbar_controls: self.toolbar_input.view(
                theme,
                &self.window,
                self.selection_confirmed,
            ),
            show_tooltip: self.tooltip.is_visible(),
            show_stroke_hud: self.stroke_hud_until.is_some_and(|t| Instant::now() < t),
            shortcuts: &self.shortcuts,
        };

        self.toolbar_layout = draw_capture_overlay(&mut self.scene, &view, text_engine);
        if self.toolbar_input.sync(&self.toolbar_layout) {
            self.window.request_redraw();
        }
        if let Some(scan) = &mut self.scan {
            scan.draw(
                &mut self.scene,
                text_engine,
                view.scale_factor,
                view.viewport_logical,
                self.toolbar_layout.bar_rect,
                self.doc.crop_logical_rect(),
                self.cursor_logical,
                view.toolbar_controls.dark,
            );
        }
        self.tr.draw(
            &mut self.scene,
            text_engine,
            view.scale_factor,
            view.viewport_logical,
            self.toolbar_layout.bar_rect,
            &self.doc,
            self.cursor_logical,
            view.toolbar_controls.dark,
        );
        if let Some(hint) = if self.quick_ocr_busy() {
            Some(schim_core::i18n::t().quick_ocr_busy)
        } else {
            self.quick_error
        } {
            schim_render::overlays::draw_ocr_hint(
                &mut self.scene,
                text_engine,
                schim_render::kurbo::Affine::scale(f64::from(view.scale_factor)),
                view.viewport_logical,
                hint,
                view.toolbar_controls.dark,
                &[self.toolbar_layout.bar_rect],
            );
        }
        let full = schim_core::RectF::new(
            0.0,
            0.0,
            self.base_layer.width() as f32,
            self.base_layer.height() as f32,
        );
        let scene_ready = now();
        let mut times = schim_render::context::SurfaceTimings::default();
        let result = gpu.render_surface_frame(
            &mut self.win_surface,
            &self.scene,
            peniko::Color::TRANSPARENT,
            Some(self.base_layer.placement(full)),
            self.first_render.map(|_| &mut times),
        );
        let done = now();
        let display_id = self.monitor.id.0;
        match result {
            Err(e) => {
                tracing::error!(display = display_id, error = %e, "overlay render_scene_to_surface failed")
            }
            Ok(false) => {
                if let Some((trace, _)) = self.first_render {
                    let retry_ms = 8u64 << self.retries.min(4);
                    self.retries = self.retries.saturating_add(1);
                    self.next_retry = (self.retries <= 8)
                        .then(|| Instant::now() + std::time::Duration::from_millis(retry_ms));
                    tracing::debug!(
                        retries = self.retries,
                        retry_ms,
                        scheduled = self.next_retry.is_some(),
                        render_us = done - redraw,
                        capture = trace.id,
                        display = display_id,
                        elapsed_us = done,
                        "capture first frame skipped"
                    );
                }
            }
            Ok(true) => {
                if let Some((trace, ready)) = self.first_render.take() {
                    self.next_retry = None;
                    self.preview.take();
                    tracing::debug!(
                        capture = trace.id,
                        display = display_id,
                        redraw_at_us = redraw,
                        ready_to_redraw_us = redraw - ready,
                        text_us = text_ready - redraw,
                        filters_us = filters_ready - text_ready,
                        scene_us = scene_ready - filters_ready,
                        "capture first scene"
                    );
                    tracing::debug!(
                        capture = trace.id,
                        display = display_id,
                        retries = self.retries,
                        vello_us = times.vello,
                        acquire_us = times.acquire,
                        encode_us = times.encode,
                        submit_us = times.submit,
                        present_us = times.present,
                        render_us = done - redraw,
                        elapsed_us = done,
                        "first capture render returned"
                    );
                }
            }
        }
    }

    /// Identity of this overlay's GPU base layer, for releasing its filter passes on close.
    pub fn base_layer_id(&self) -> u64 {
        self.base_layer.id()
    }

    /// Resolve before dispatch so redraw, OCR and recording use the same display.
    pub fn enter_target(
        sessions: &std::collections::HashMap<winit::window::WindowId, Self>,
        focused: winit::window::WindowId,
    ) -> winit::window::WindowId {
        use window_snap::Focus;
        if sessions
            .get(&focused)
            .is_some_and(|s| !s.modifiers.is_empty())
        {
            return focused;
        }
        window_snap::enter_target(
            focused,
            sessions.iter().map(|(&id, s)| {
                let state = if s.selection_confirmed || !matches!(s.drag_mode, DragMode::None) {
                    Focus::Editing
                } else if s.hovered_window.is_some() {
                    Focus::Preview
                } else {
                    Focus::Empty
                };
                (id, state)
            }),
        )
    }

    pub fn set_modifiers(&mut self, mods: ModifiersState) {
        self.modifiers = mods;
    }

    pub fn on_cursor_left(&mut self) -> SessionAction {
        if !self.selection_confirmed
            && matches!(self.drag_mode, DragMode::None)
            && self.hovered_window.take().is_some()
        {
            SessionAction::Redraw
        } else {
            SessionAction::None
        }
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> SessionAction {
        self.toolbar_input.controls.focus = None;
        let action = self.handle_cursor_moved(phys_x, phys_y);
        let hovered = match self.drag_mode {
            DragMode::None => self.toolbar_layout.hit_test(self.cursor_logical),
            _ => None,
        };
        // Every move already repaints this overlay, so a hidden tooltip needs no extra frame.
        self.tooltip.set_hovered(hovered, Instant::now());
        self.refresh_cursor();
        action
    }

    /// Advances the toolbar tooltip's hover delay and the floating stroke-width HUD timeout.
    pub fn poll_tooltip(&mut self, now: Instant) -> TooltipPoll {
        let tip = self.tooltip.poll(now);
        let hud = match self.stroke_hud_until {
            Some(until) if now >= until => {
                self.stroke_hud_until = None;
                TooltipPoll::Show
            }
            Some(until) => TooltipPoll::At(until),
            None => TooltipPoll::Idle,
        };
        match (tip, hud) {
            (TooltipPoll::Show, _) | (_, TooltipPoll::Show) => TooltipPoll::Show,
            (TooltipPoll::At(a), TooltipPoll::At(b)) => TooltipPoll::At(a.min(b)),
            (TooltipPoll::At(a), TooltipPoll::Idle) | (TooltipPoll::Idle, TooltipPoll::At(a)) => {
                TooltipPoll::At(a)
            }
            (TooltipPoll::Idle, TooltipPoll::Idle) => TooltipPoll::Idle,
        }
    }

    fn active_stroke_width(&self) -> f32 {
        self.stroke_widths.width_for(self.active_tool)
    }

    /// Adjusts the active tool's thickness via mouse wheel or trackpad scroll while editing.
    /// Does nothing before selection confirmation, during drags/OCR/IME, or on tools without
    /// a thickness concept (e.g. `Select` or `Mosaic`/`Blur` marquee mode).
    pub fn on_mouse_wheel(&mut self, delta: MouseScrollDelta, phase: TouchPhase) -> SessionAction {
        if self.toolbar_input.controls.expanded {
            return SessionAction::None;
        }
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.wheel_accum.reset();
        }
        if !self.selection_confirmed
            || self.ocr_mode
            || self.ime_edit.is_some()
            || !matches!(self.drag_mode, DragMode::None)
            || !self.active_tool.supports_stroke_width(self.filter_mode)
        {
            return SessionAction::None;
        }
        let steps = match delta {
            MouseScrollDelta::LineDelta(_, y) => self.wheel_accum.push_line_delta(y),
            MouseScrollDelta::PixelDelta(pos) => self
                .wheel_accum
                .push_pixel_delta(pos.y, self.monitor.scale_factor),
        };
        if steps == 0 {
            return SessionAction::None;
        }
        let _ = self
            .stroke_widths
            .step_for(self.active_tool, self.filter_mode, steps);
        self.stroke_hud_until = Some(Instant::now() + STROKE_HUD_DURATION);
        SessionAction::Redraw
    }

    fn handle_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> SessionAction {
        let s = f64::from(self.monitor.scale_factor.max(0.1));
        let pt = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
        self.cursor_logical = pt;

        match &mut self.drag_mode {
            DragMode::None => {
                if !self.selection_confirmed {
                    self.hovered_window = window_snap::hit(&self.windows_local, pt);
                }
                SessionAction::Redraw
            }
            DragMode::Selecting { anchor } => {
                self.selection_rect = Some(RectF::from_points(*anchor, pt));
                SessionAction::Redraw
            }
            DragMode::ResizingSelection { handle } => {
                if let Some(sel) = self.selection_rect {
                    let updated = drag_rect_handle(sel.normalized(), *handle, pt);
                    self.selection_rect = Some(updated);
                    self.sync_crop_rect(updated);
                }
                SessionAction::Redraw
            }
            DragMode::MovingSelection { last, .. } => {
                if let Some(mut sel) = self.selection_rect {
                    let dx = pt.x - last.x;
                    let dy = pt.y - last.y;
                    *last = pt;
                    let max_w = self.monitor.logical_rect.width as f32;
                    let max_h = self.monitor.logical_rect.height as f32;
                    sel.x = (sel.x + dx).clamp(0.0, (max_w - sel.width).max(0.0));
                    sel.y = (sel.y + dy).clamp(0.0, (max_h - sel.height).max(0.0));
                    self.selection_rect = Some(sel);
                    self.sync_crop_rect(sel);
                }
                SessionAction::Redraw
            }
            DragMode::OcrSelecting { anchor } => {
                if let Some(ocr_doc) = &self.doc.ocr_cache {
                    let (_, rects) = ocr_doc.extract_selection(*anchor, pt);
                    self.ocr_selected_rects = rects;
                }
                SessionAction::Redraw
            }
            DragMode::DrawingNode { node_id, anchor } => {
                let id = *node_id;
                let anchor = *anchor;
                if let Some(node) = self.doc.get_node_mut(id) {
                    update_drawing_node(node, anchor, pt);
                }
                SessionAction::Redraw
            }
            DragMode::DraggingHandle {
                node_id, handle, ..
            } => {
                let id = *node_id;
                let h = *handle;
                if let Some(node) = self.doc.get_node_mut(id) {
                    node.apply_handle_drag(h, pt);
                }
                SessionAction::Redraw
            }
            DragMode::MovingNode { node_id, last, .. } => {
                let id = *node_id;
                let dx = pt.x - last.x;
                let dy = pt.y - last.y;
                *last = pt;
                if let Some(node) = self.doc.get_node_mut(id) {
                    node.translate(dx, dy);
                }
                SessionAction::Redraw
            }
        }
    }

    pub fn on_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        let mut hid_tooltip = false;
        if state == ElementState::Pressed {
            hid_tooltip = self.tooltip.dismiss();
            hid_tooltip |= self.toolbar_input.controls.focus.take().is_some();
            if self.toolbar_input.outside_press(
                &self.toolbar_layout,
                self.cursor_logical,
                button == MouseButton::Left,
            ) {
                self.clicks.reset();
                return SessionAction::Redraw;
            }
            hid_tooltip |= self.toolbar_input.controls.expanded;
        }
        let action = self.handle_mouse_input(state, button, gpu, filters, text_engine);
        self.refresh_cursor();
        match action {
            SessionAction::None if hid_tooltip => SessionAction::Redraw,
            action => action,
        }
    }

    /// Resize handle of the confirmed selection under `pt`, if any.
    fn selection_resize_handle_at(&self, pt: PointF) -> Option<ControlHandleKind> {
        let sel = self.selection_rect?;
        hit_test_rect_resize(sel, pt, SELECTION_EDGE_GRAB, SELECTION_CORNER_GRAB)
    }

    /// Cursor that tells the user what a press at the current point would do. Mirrors the
    /// hit-test order of `handle_mouse_input`.
    fn desired_cursor(&self) -> CursorIcon {
        match &self.drag_mode {
            DragMode::ResizingSelection { handle } => return handle_cursor(*handle),
            DragMode::DraggingHandle { handle, .. } => return handle_cursor(*handle),
            DragMode::MovingSelection { .. } | DragMode::MovingNode { .. } => {
                return CursorIcon::Move;
            }
            DragMode::Selecting { .. } | DragMode::OcrSelecting { .. } => {
                return CursorIcon::Default;
            }
            DragMode::DrawingNode { .. } => return CursorIcon::Crosshair,
            DragMode::None => {}
        }

        let pt = self.cursor_logical;
        if self.tr.contains(pt) || self.scan.as_ref().is_some_and(|s| s.contains(pt)) {
            return CursorIcon::Pointer;
        }
        if !self.selection_confirmed
            || self.ocr_mode
            || self.ime_edit.is_some()
            || self.toolbar_layout.contains(pt)
        {
            return CursorIcon::Default;
        }

        if let Some(handle) = self
            .doc
            .selected_node
            .and_then(|id| self.doc.get_node(id))
            .and_then(|node| node.hit_test_handle(pt, 8.0))
        {
            return handle_cursor(handle);
        }

        if self.active_tool == ToolKind::Text {
            return CursorIcon::Text;
        }
        if self.active_tool != ToolKind::Select {
            return CursorIcon::Crosshair;
        }
        if self
            .doc
            .annotations
            .iter()
            .any(|n| n.hit_test_node(pt, 7.0))
        {
            return CursorIcon::Move;
        }
        if let Some(handle) = self.selection_resize_handle_at(pt) {
            return handle_cursor(handle);
        }
        if self
            .selection_rect
            .is_some_and(|s| s.normalized().contains(pt))
        {
            return CursorIcon::Move;
        }
        CursorIcon::Default
    }

    fn refresh_cursor(&mut self) {
        let icon = self.desired_cursor();
        if icon != self.cursor_icon {
            self.cursor_icon = icon;
            self.window.set_cursor(icon);
        }
    }

    fn handle_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if button == MouseButton::Middle && state == ElementState::Released {
            self.clicks.release(self.cursor_logical);
        }
        if state == ElementState::Pressed {
            if let Some(scan) = &mut self.scan {
                if button == MouseButton::Left && scan.contains(self.cursor_logical) {
                    match scan.click(self.cursor_logical) {
                        crate::barcode::Action::Close => self.scan = None,
                        crate::barcode::Action::Retry => return self.scan_code(),
                        crate::barcode::Action::Stay => {}
                    }
                    return SessionAction::Redraw;
                }
                self.scan = None;
                if button == MouseButton::Right {
                    return SessionAction::Redraw;
                }
            }
            match button {
                MouseButton::Middle => return self.on_middle_press(gpu, filters, text_engine),
                MouseButton::Right => return self.on_right_press(gpu, filters, text_engine),
                _ => {}
            }
        }

        if button != MouseButton::Left {
            return SessionAction::None;
        }

        let pt = self.cursor_logical;
        match state {
            ElementState::Pressed => {
                if let Some(close) = self.tr.click(pt, &mut self.doc, &self.window) {
                    if close {
                        self.ocr_pending.cancel();
                        if self.intent == CaptureIntent::Translate {
                            return SessionAction::CloseAll;
                        }
                    }
                    return SessionAction::Redraw;
                }
                let is_double_click = self.clicks.press(ClickButton::Left, Instant::now(), pt);

                if let Some(ime) = self.ime_edit.take() {
                    commit_ime_edit(ime, &mut self.doc);
                }

                if self.selection_confirmed {
                    if let Some(btn) = self.toolbar_layout.action_at(pt) {
                        return self.handle_toolbar_button(btn, gpu, filters, text_engine);
                    }
                    if self.toolbar_layout.contains(pt) {
                        self.clicks.reset();
                        return SessionAction::None;
                    }
                }

                if self.ocr_mode {
                    self.drag_mode = DragMode::OcrSelecting { anchor: pt };
                    self.ocr_selected_rects.clear();
                    return SessionAction::Redraw;
                }

                if !self.selection_confirmed {
                    self.drag_mode = DragMode::Selecting { anchor: pt };
                    self.selection_rect = Some(RectF::new(pt.x, pt.y, 0.0, 0.0));
                    return SessionAction::Redraw;
                }

                if let Some(sel_id) = self.doc.selected_node
                    && let Some(node) = self.doc.get_node(sel_id).cloned()
                    && let Some(handle) = node.hit_test_handle(pt, 8.0)
                {
                    self.drag_mode = DragMode::DraggingHandle {
                        node_id: sel_id,
                        handle,
                        before: node,
                    };
                    return SessionAction::Redraw;
                }

                if self.active_tool == ToolKind::Select {
                    if let Some(hit_id) = self.doc.select_at(pt, 7.0) {
                        if is_double_click
                            && let Some(AnnotationNode::Text {
                                origin,
                                content,
                                font,
                                ..
                            }) = self.doc.get_node(hit_id).cloned()
                        {
                            self.open_ime_at(Some(hit_id), origin, &content, font);
                            return SessionAction::Redraw;
                        }
                        if let Some(node) = self.doc.get_node(hit_id).cloned() {
                            self.drag_mode = DragMode::MovingNode {
                                node_id: hit_id,
                                last: pt,
                                before: node,
                            };
                        }
                        return SessionAction::Redraw;
                    }

                    let sel_norm = self.selection_rect.map(RectF::normalized);
                    if let Some(handle) = self.selection_resize_handle_at(pt) {
                        self.drag_mode = DragMode::ResizingSelection { handle };
                        return SessionAction::Redraw;
                    }
                    // Only blank space gets here: annotations (text editing, moving) and the
                    // selection's resize handles above keep their own double-click behaviour.
                    if is_double_click
                        && let Some(slot) = self.gesture_action(MouseGesture::DoubleLeftClick)
                    {
                        return self.run_capture_action(slot, gpu, filters, text_engine);
                    }
                    if let Some(norm) = sel_norm
                        && norm.contains(pt)
                    {
                        if is_double_click {
                            // Built-in fallback while no action is bound to a left double-click.
                            self.copy_selection_to_clipboard(gpu, filters, text_engine);
                            return SessionAction::CloseAll;
                        }
                        self.drag_mode = DragMode::MovingSelection {
                            last: pt,
                            before_crop: norm,
                        };
                        return SessionAction::Redraw;
                    }
                    return SessionAction::Redraw;
                }

                match self.active_tool {
                    ToolKind::Text => {
                        if let Some(hit_id) = self.doc.select_at(pt, 6.0)
                            && let Some(AnnotationNode::Text {
                                origin,
                                content,
                                font,
                                ..
                            }) = self.doc.get_node(hit_id).cloned()
                        {
                            self.open_ime_at(Some(hit_id), origin, &content, font);
                            return SessionAction::Redraw;
                        }
                        let stroke_w = self.active_stroke_width();
                        let style = TextStyle {
                            font_size: (stroke_w * 4.0 + 8.0).clamp(14.0, 48.0),
                            color: self.active_color,
                            ..Default::default()
                        };
                        self.open_ime_at(None, pt, "", style);
                        SessionAction::Redraw
                    }
                    ToolKind::StepCounter => {
                        let radius = (self.active_stroke_width() * 3.0 + 6.0).clamp(11.0, 24.0);
                        self.doc.add_node(AnnotationNode::StepCounter {
                            id: 0,
                            center: pt,
                            index: 0,
                            radius,
                            color: self.active_color,
                        });
                        SessionAction::Redraw
                    }
                    tool => {
                        let node = create_initial_node(
                            tool,
                            pt,
                            self.active_color,
                            self.active_stroke_width(),
                            self.filter_mode,
                        );
                        let id = self.doc.add_node(node);
                        self.drag_mode = DragMode::DrawingNode {
                            node_id: id,
                            anchor: pt,
                        };
                        SessionAction::Redraw
                    }
                }
            }
            ElementState::Released => {
                self.clicks.release(pt);
                let mode = std::mem::replace(&mut self.drag_mode, DragMode::None);
                match mode {
                    DragMode::Selecting { anchor } => {
                        let candidate = self.hovered_window.map(|i| &self.windows_local[i]);
                        if let Some((sel, snapped)) = window_snap::resolve(anchor, pt, candidate) {
                            self.confirm_selection(sel, snapped)
                        } else {
                            self.selection_rect = None;
                            self.hovered_window = window_snap::hit(&self.windows_local, pt);
                            tracing::debug!(
                                capture = self.capture_id,
                                "selection below threshold without window"
                            );
                            SessionAction::Redraw
                        }
                    }
                    DragMode::OcrSelecting { anchor } => {
                        if let Some(ocr_doc) = &self.doc.ocr_cache {
                            let (txt, rects) = ocr_doc.extract_selection(anchor, pt);
                            self.ocr_selected_rects = rects;
                            if !txt.trim().is_empty() {
                                let _ = default_clipboard().copy_text(&txt);
                                tracing::info!(
                                    chars = txt.chars().count(),
                                    "copied Live-Text OCR selection"
                                );
                            }
                        }
                        SessionAction::Redraw
                    }
                    DragMode::ResizingSelection { .. } => {
                        if let Some(sel) = self.selection_rect {
                            let phys =
                                PhysicalRect::from_logical_rect_f(sel, self.monitor.scale_factor);
                            self.doc.set_crop_rect_recorded(phys);
                            self.doc.ocr_cache = None;
                        }
                        SessionAction::Redraw
                    }
                    DragMode::MovingSelection { before_crop, .. } => {
                        if let Some(sel) = self.selection_rect
                            && sel != before_crop
                        {
                            let phys =
                                PhysicalRect::from_logical_rect_f(sel, self.monitor.scale_factor);
                            self.doc.set_crop_rect_recorded(phys);
                            self.doc.ocr_cache = None;
                        }
                        SessionAction::Redraw
                    }
                    DragMode::DraggingHandle {
                        node_id, before, ..
                    }
                    | DragMode::MovingNode {
                        node_id, before, ..
                    } => {
                        self.doc.commit_node_edit(node_id, before);
                        SessionAction::Redraw
                    }
                    DragMode::DrawingNode { node_id, .. } => {
                        if let Some(node) = self.doc.get_node(node_id) {
                            let b = node.bounding_rect();
                            if b.width < 2.0 && b.height < 2.0 {
                                self.doc.remove_node(node_id);
                            }
                        }
                        SessionAction::Redraw
                    }
                    DragMode::None => SessionAction::None,
                }
            }
        }
    }

    fn on_middle_press(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if !matches!(self.drag_mode, DragMode::None) {
            return SessionAction::None;
        }
        let double = self
            .clicks
            .press(ClickButton::Middle, Instant::now(), self.cursor_logical);
        let action = self.gesture_action(MouseGesture::MiddleClick).or_else(|| {
            if double {
                self.gesture_action(MouseGesture::DoubleMiddleClick)
            } else {
                None
            }
        });
        match action {
            Some(slot) => self.run_capture_action(slot, gpu, filters, text_engine),
            None => SessionAction::None,
        }
    }

    /// A right press backs out one step (commit text → leave OCR → drop the selection →
    /// close). When the press completes a right double-click bound to an action and the
    /// first press found a confirmed selection, the first press's step is undone and the
    /// action runs instead.
    fn on_right_press(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        let is_double = self
            .clicks
            .press(ClickButton::Right, Instant::now(), self.cursor_logical);
        let restore = self.right_click_restore.take();
        if is_double
            && let Some(snapshot) = restore
            && let Some(slot) = self
                .shortcuts
                .capture_action_for(self.gesture_binding(MouseGesture::DoubleRightClick))
        {
            self.selection_rect = snapshot.selection_rect;
            self.selection_confirmed = true;
            self.doc.selected_node = snapshot.selected_node;
            return self.run_capture_action(slot, gpu, filters, text_engine);
        }
        self.right_click_restore = self.selection_confirmed.then_some(SelectionSnapshot {
            selection_rect: self.selection_rect,
            selected_node: self.doc.selected_node,
        });

        if let Some(ime) = self.ime_edit.take() {
            commit_ime_edit(ime, &mut self.doc);
            return SessionAction::Redraw;
        }
        if self.ocr_mode || self.ocr_pending.is_waiting() {
            self.exit_ocr_mode();
            return SessionAction::Redraw;
        }
        if self.selection_confirmed {
            self.tr
                .invalidate(&mut self.doc, &mut self.ocr_pending, true);
            self.selection_confirmed = false;
            self.hovered_window = window_snap::hit(&self.windows_local, self.cursor_logical);
            self.selection_rect = None;
            self.doc.selected_node = None;
            return SessionAction::Redraw;
        }
        SessionAction::CloseAll
    }

    fn gesture_binding(&self, gesture: MouseGesture) -> HotkeyBinding {
        HotkeyBinding::mouse(shortcut_modifiers(self.modifiers), gesture)
    }

    /// The after-capture action bound to `gesture` with the held modifiers, once the
    /// selection is confirmed.
    fn gesture_action(&self, gesture: MouseGesture) -> Option<ShortcutSlot> {
        if !self.selection_confirmed {
            return None;
        }
        self.shortcuts
            .capture_action_for(self.gesture_binding(gesture))
    }

    /// Runs an after-capture action slot (see `ShortcutSlot::CAPTURE_ACTION_SLOTS`).
    fn run_capture_action(
        &mut self,
        slot: ShortcutSlot,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if let Some(ime) = self.ime_edit.take() {
            commit_ime_edit(ime, &mut self.doc);
        }
        match slot {
            ShortcutSlot::CaptureCopy => {
                self.copy_selection_to_clipboard(gpu, filters, text_engine);
                SessionAction::CloseAll
            }
            ShortcutSlot::CaptureSave => {
                self.save_selection_to_disk(gpu, filters, text_engine);
                SessionAction::CloseAll
            }
            ShortcutSlot::LocalPin => self.build_pin_handoff(gpu, filters, text_engine),
            ShortcutSlot::LocalOcr => {
                self.toggle_ocr_mode();
                SessionAction::Redraw
            }
            ShortcutSlot::CaptureScroll => self.build_scroll_capture_handoff(),
            ShortcutSlot::CaptureEdit => {
                self.scan = None;
                let tool = if self.active_tool == ToolKind::Pen {
                    ToolKind::Select
                } else {
                    ToolKind::Pen
                };
                self.handle_toolbar_button(ToolbarButtonKind::Tool(tool), gpu, filters, text_engine)
            }
            ShortcutSlot::CaptureCancel => SessionAction::CloseAll,
            _ => SessionAction::None,
        }
    }

    pub fn on_key_input(
        &mut self,
        event: &KeyEvent,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if event.logical_key == Key::Named(NamedKey::Escape)
            && event.state == ElementState::Pressed
            && self.ime_edit.is_none()
            && !self.toolbar_input.handles_escape(event.repeat)
        {
            if self.scan.take().is_some() {
                return SessionAction::Redraw;
            }
            if self.tr.back() {
                return SessionAction::Redraw;
            }
            if self.intent == CaptureIntent::Translate {
                return SessionAction::CloseAll;
            }
        }
        let action = self.handle_key_input(event, gpu, filters, text_engine);
        self.refresh_cursor();
        action
    }

    fn handle_key_input(
        &mut self,
        event: &KeyEvent,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if event.state != ElementState::Pressed {
            return SessionAction::None;
        }
        let logical_key = &event.logical_key;

        if let Key::Named(NamedKey::Shift) = logical_key
            && self.toolbar_input.controls.focus.is_none()
            && !self.toolbar_input.controls.expanded
        {
            self.color_format = self.color_format.next();
            return SessionAction::Redraw;
        }

        if let Some(ime) = self.ime_edit.take() {
            if matches!(logical_key, Key::Named(NamedKey::Escape)) {
                commit_ime_edit(ime, &mut self.doc);
                return SessionAction::Redraw;
            }
            self.ime_edit = Some(ime);
            return SessionAction::None;
        }

        // Plain Esc always takes the built-in back-out path below, so with the default
        // `capture_cancel = "Escape"` it still leaves OCR / deselects / resets the tool first.
        let pressed_binding = key_event_to_binding(event.physical_key, self.modifiers)
            .filter(|b| *b != HotkeyBinding::key_only(ShortcutKey::Escape));
        if self.selection_confirmed {
            let shortcut = pressed_binding.and_then(|b| self.shortcuts.capture_action_for(b));
            if matches!(self.drag_mode, DragMode::None) {
                match self.toolbar_input.key(
                    logical_key,
                    self.modifiers,
                    event.repeat,
                    shortcut.is_some(),
                    &self.toolbar_layout,
                ) {
                    Navigation::Pass => {}
                    Navigation::Redraw => {
                        self.tooltip.dismiss();
                        return SessionAction::Redraw;
                    }
                    Navigation::Activate(kind) => {
                        self.tooltip.dismiss();
                        return self.handle_toolbar_button(kind, gpu, filters, text_engine);
                    }
                }
            }
            if let Some(slot) = shortcut {
                self.toolbar_input.dismiss();
                return self.run_capture_action(slot, gpu, filters, text_engine);
            }
        } else if pressed_binding == Some(self.shortcuts.local_copy_color) {
            let phys_x = (self.cursor_logical.x * self.monitor.scale_factor).round() as i32;
            let phys_y = (self.cursor_logical.y * self.monitor.scale_factor).round() as i32;
            let pixel = self.base_frame.sample_clamped(phys_x, phys_y);
            let formatted = self.color_format.format(pixel);
            if let Err(e) = default_clipboard().copy_text(&formatted) {
                tracing::error!(error = %e, "failed to copy pixel color");
            } else {
                tracing::info!(color = %formatted, "copied picked pixel color");
            }
            return SessionAction::CloseAll;
        } else if !event.repeat && matches!(logical_key, Key::Named(NamedKey::Enter)) {
            return self.confirm_hovered();
        }

        let cmd = crate::settings_window::primary_modifier(self.modifiers);
        let shift = self.modifiers.shift_key();

        match logical_key {
            Key::Named(NamedKey::Escape) => {
                if self.ocr_mode || self.ocr_pending.is_waiting() {
                    self.exit_ocr_mode();
                    SessionAction::Redraw
                } else if self.doc.selected_node.is_some() {
                    self.doc.selected_node = None;
                    SessionAction::Redraw
                } else if self.active_tool != ToolKind::Select {
                    self.active_tool = ToolKind::Select;
                    self.wheel_accum.reset();
                    self.stroke_hud_until = None;
                    SessionAction::Redraw
                } else {
                    SessionAction::CloseAll
                }
            }
            Key::Named(NamedKey::Backspace | NamedKey::Delete) => {
                if let Some(sel_id) = self.doc.selected_node {
                    self.doc.remove_node(sel_id);
                    SessionAction::Redraw
                } else {
                    SessionAction::None
                }
            }
            Key::Character(ch) => {
                let lower = ch.to_ascii_lowercase();
                // ⌘C is a fixed copy alias next to the configurable `capture_copy`.
                if cmd && lower == "c" && self.selection_confirmed {
                    self.copy_selection_to_clipboard(gpu, filters, text_engine);
                    return SessionAction::CloseAll;
                }
                // ⇧⌘S opens Save As… unless the user bound ⇧⌘S to another capture action above.
                if cmd && shift && lower == "s" && self.selection_confirmed {
                    return self.prepare_save_as(gpu, filters, text_engine);
                }
                if cmd && lower == "z" {
                    if shift {
                        self.doc.redo();
                    } else {
                        self.doc.undo();
                    }
                    self.sync_selection_from_doc();
                    return SessionAction::Redraw;
                }
                SessionAction::None
            }
            _ => SessionAction::None,
        }
    }

    fn handle_toolbar_button(
        &mut self,
        btn: ToolbarButtonKind,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if btn != ToolbarButtonKind::More {
            self.toolbar_input.dismiss();
        }
        self.clicks.reset();
        match btn {
            ToolbarButtonKind::More => {
                self.toolbar_input.toggle();
                SessionAction::Redraw
            }
            ToolbarButtonKind::Watermark => {
                self.exit_ocr_mode();
                self.active_tool = ToolKind::Select;
                let (pt, style) = crate::editor_helpers::watermark(
                    self.doc.crop_logical_rect(),
                    self.active_color,
                );
                self.open_ime_at(None, pt, schim_core::i18n::t().watermark_sample, style);
                SessionAction::Redraw
            }
            ToolbarButtonKind::Tool(t) => {
                self.exit_ocr_mode();
                self.active_tool = t;
                self.wheel_accum.reset();
                self.stroke_hud_until = None;
                SessionAction::Redraw
            }
            ToolbarButtonKind::FilterMode(mode) => {
                self.filter_mode = mode;
                self.wheel_accum.reset();
                self.stroke_hud_until = None;
                SessionAction::Redraw
            }
            ToolbarButtonKind::ColorSwatch(c) => {
                self.active_color = c;
                self.doc.set_selected_color(c);
                SessionAction::Redraw
            }
            ToolbarButtonKind::StrokeDecrease => {
                if self
                    .stroke_widths
                    .step_for(self.active_tool, self.filter_mode, -1)
                    .is_some()
                {
                    SessionAction::Redraw
                } else {
                    SessionAction::None
                }
            }
            ToolbarButtonKind::StrokeIndicator => SessionAction::None,
            ToolbarButtonKind::StrokeIncrease => {
                if self
                    .stroke_widths
                    .step_for(self.active_tool, self.filter_mode, 1)
                    .is_some()
                {
                    SessionAction::Redraw
                } else {
                    SessionAction::None
                }
            }
            ToolbarButtonKind::Undo => {
                self.doc.undo();
                self.sync_selection_from_doc();
                SessionAction::Redraw
            }
            ToolbarButtonKind::Redo => {
                self.doc.redo();
                self.sync_selection_from_doc();
                SessionAction::Redraw
            }
            ToolbarButtonKind::Pin => self.build_pin_handoff(gpu, filters, text_engine),
            ToolbarButtonKind::Scan => self.scan_code(),
            ToolbarButtonKind::Translate => self.start_translation(),
            ToolbarButtonKind::Ocr => {
                if self.tr.recognizing {
                    return SessionAction::None;
                }
                self.toggle_ocr_mode();
                SessionAction::Redraw
            }
            ToolbarButtonKind::RecordMp4 => self.build_recording_handoff(RecordingFormat::Mp4),
            ToolbarButtonKind::RecordGif => self.build_recording_handoff(RecordingFormat::Gif),
            ToolbarButtonKind::ScrollCapture => self.build_scroll_capture_handoff(),
            ToolbarButtonKind::Save => {
                self.save_selection_to_disk(gpu, filters, text_engine);
                SessionAction::CloseAll
            }
            ToolbarButtonKind::SaveAs => self.prepare_save_as(gpu, filters, text_engine),
            ToolbarButtonKind::Copy => {
                self.copy_selection_to_clipboard(gpu, filters, text_engine);
                SessionAction::CloseAll
            }
            ToolbarButtonKind::Cancel => SessionAction::CloseAll,
        }
    }

    fn build_pin_handoff(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if let Some(ime) = self.ime_edit.take() {
            commit_ime_edit(ime, &mut self.doc);
        }
        if self.auto_save_enabled {
            let payload = if self.doc.translation.is_empty() && self.doc.annotations.is_empty() {
                Some(AutoSavePayload::FrameCrop {
                    frame: Arc::clone(&self.base_frame),
                    crop: self.doc.crop_rect,
                })
            } else {
                match export_document_rgba(
                    gpu,
                    filters,
                    text_engine,
                    &mut self.doc,
                    Some(&self.base_layer),
                ) {
                    Ok(frame) => Some(AutoSavePayload::Frame(frame)),
                    Err(e) => {
                        tracing::error!(error = %e, "offscreen GPU export for pin auto-save failed");
                        None
                    }
                }
            };
            if let Some(payload) = payload {
                self.auto_save_job = Some(AutoSaveJob {
                    kind: AutoSaveCaptureKind::Capture,
                    payload,
                    manual_save_dir: None,
                    export: self.screenshot_export,
                });
            }
        }
        SessionAction::PinDocument {
            monitor: self.monitor.clone(),
            doc: Box::new(self.doc.clone()),
        }
    }

    fn build_recording_handoff(&self, format: RecordingFormat) -> SessionAction {
        let sel = self
            .selection_rect
            .unwrap_or_else(|| self.doc.crop_logical_rect())
            .normalized();
        SessionAction::BeginRecording {
            monitor: self.monitor.clone(),
            region_local: LogicalRect::new(
                f64::from(sel.x),
                f64::from(sel.y),
                f64::from(sel.width),
                f64::from(sel.height),
            ),
            format,
        }
    }

    fn build_scroll_capture_handoff(&self) -> SessionAction {
        let sel = self
            .selection_rect
            .unwrap_or_else(|| self.doc.crop_logical_rect())
            .normalized();
        SessionAction::BeginScrollCapture {
            monitor: self.monitor.clone(),
            region_local: LogicalRect::new(
                f64::from(sel.x),
                f64::from(sel.y),
                f64::from(sel.width),
                f64::from(sel.height),
            ),
        }
    }

    /// Enters OCR mode, recognizing the selection first unless it is cached. Pressing
    /// again while recognition runs cancels the wait.
    fn toggle_ocr_mode(&mut self) {
        self.scan = None;
        if self.ocr_mode || self.ocr_pending.is_waiting() {
            self.exit_ocr_mode();
            return;
        }
        if self.doc.ocr_cache.is_some() {
            self.enter_ocr_mode();
        } else {
            self.request_ocr();
        }
    }

    fn exit_ocr_mode(&mut self) {
        if self.tr.recognizing {
            self.tr = Default::default();
        }
        self.ocr_mode = false;
        self.ocr_selected_rects.clear();
        self.ocr_pending.cancel();
    }

    /// Copies the cached recognition and switches to Live-Text selection.
    fn enter_ocr_mode(&mut self) {
        if let Some(ocr_doc) = &self.doc.ocr_cache {
            let merged = ocr_doc.merged_text();
            if !merged.trim().is_empty() {
                let _ = default_clipboard().copy_text(&merged);
                tracing::info!(
                    lines = ocr_doc.lines.len(),
                    "Vision OCR recognized and copied text to clipboard"
                );
            }
            self.ocr_mode = true;
        }
    }

    pub fn quick_ocr_busy(&self) -> bool {
        self.intent == CaptureIntent::QuickOcr && self.ocr_pending.is_waiting()
    }

    fn retry_quick(&mut self, hint: &'static str) {
        self.selection_confirmed = false;
        self.selection_rect = None;
        self.quick_error = Some(hint);
    }

    fn scan_code(&mut self) -> SessionAction {
        self.exit_ocr_mode();
        self.tr
            .invalidate(&mut self.doc, &mut self.ocr_pending, true);
        self.scan = Some(crate::barcode::Scan::start(
            &self.window,
            self.base_frame.clone(),
            self.doc.crop_rect,
        ));
        SessionAction::Redraw
    }

    fn start_translation(&mut self) -> SessionAction {
        self.exit_ocr_mode();
        self.tr.begin(&mut self.doc);
        self.request_ocr();
        if !self.ocr_pending.is_waiting() {
            self.tr.fail()
        }
        SessionAction::Redraw
    }
    fn request_ocr(&mut self) {
        let target = self.window.id();
        let ticket = self.ocr_pending.begin();
        match OcrRequest::from_doc(&mut self.doc, self.ocr_accurate, target, ticket) {
            Ok(request) => self.ocr_request = Some(request),
            Err(e) => {
                self.ocr_pending.cancel();
                if self.intent == CaptureIntent::QuickOcr {
                    self.retry_quick(schim_core::i18n::t().quick_ocr_failed);
                }
                tracing::error!(error = %e, "failed to prepare OCR frame");
            }
        }
    }

    /// The recognition this session asked for during the last event, if any.
    pub fn take_ocr_request(&mut self) -> Option<OcrRequest> {
        self.ocr_request.take()
    }

    /// Applies a background recognition, unless the user moved on since asking for it.
    pub fn on_ocr_done(&mut self, done: OcrDone) -> SessionAction {
        if !self.ocr_pending.finish(done.ticket) || done.crop != self.doc.crop_rect {
            return SessionAction::None;
        }
        if self.tr.recognizing {
            match done.result {
                Ok(d) => self.tr.send(
                    schim_core::translation::paragraphs(&d, &self.base_frame),
                    &self.window,
                ),
                Err(_) => self.tr.fail(),
            }
            return SessionAction::Redraw;
        }
        if self.intent == CaptureIntent::QuickOcr {
            let result = done.result.map(|doc| doc.merged_text());
            return match quick_copy(result, |text| {
                default_clipboard()
                    .copy_text(text)
                    .map_err(|e| e.to_string())
            }) {
                Ok(()) => {
                    tracing::info!("quick OCR copied text to clipboard");
                    SessionAction::CloseAll
                }
                Err(hint) => {
                    self.retry_quick(hint);
                    SessionAction::Redraw
                }
            };
        }
        match done.result {
            Ok(ocr_doc) => {
                self.doc.ocr_cache = Some(Arc::new(ocr_doc));
                self.enter_ocr_mode();
                SessionAction::Redraw
            }
            Err(e) => {
                tracing::error!(error = %e, "Vision OCR failed");
                SessionAction::None
            }
        }
    }

    fn open_ime_at(
        &mut self,
        node_id: Option<NodeId>,
        origin: PointF,
        initial_text: &str,
        style: TextStyle,
    ) {
        let view_rect = RectF::new(origin.x, origin.y, 260.0, (style.font_size * 2.5).max(48.0));
        let font_size = style.font_size;
        self.ime_edit = open_ime_overlay(
            &self.window,
            view_rect,
            node_id,
            origin,
            initial_text,
            style,
            font_size,
        );
    }

    /// Shared by focused Return and an early confirmation queued before focus.
    pub(crate) fn confirm_hovered(&mut self) -> SessionAction {
        if !self.selection_confirmed
            && self.modifiers.is_empty()
            && matches!(self.drag_mode, DragMode::None)
            && let Some(i) = self.hovered_window
        {
            self.confirm_selection(window_snap::bounds(&self.windows_local[i]), true)
        } else {
            SessionAction::None
        }
    }

    fn confirm_selection(&mut self, sel: RectF, snapped: bool) -> SessionAction {
        self.toolbar_input.dismiss();
        self.toolbar_input.controls.prefer_top = self.cursor_logical.y > sel.center().y;
        self.selection_rect = Some(sel);
        self.selection_confirmed = true;
        self.hovered_window = None;
        self.sync_crop_rect(sel);
        tracing::debug!(
            capture = self.capture_id,
            display = self.monitor.id.0,
            snapped,
            width = self.doc.crop_rect.width,
            height = self.doc.crop_rect.height,
            "selection confirmed"
        );
        match self.intent {
            CaptureIntent::Translate => self.start_translation(),
            CaptureIntent::QuickOcr => {
                self.quick_error = None;
                self.request_ocr();
                SessionAction::Redraw
            }
            CaptureIntent::StartRecording(fmt) => {
                let n = sel.normalized();
                SessionAction::BeginRecording {
                    monitor: self.monitor.clone(),
                    region_local: LogicalRect::new(
                        f64::from(n.x),
                        f64::from(n.y),
                        f64::from(n.width),
                        f64::from(n.height),
                    ),
                    format: fmt,
                }
            }
            CaptureIntent::Standard => SessionAction::Redraw,
        }
    }

    fn sync_crop_rect(&mut self, rect: RectF) {
        self.scan = None;
        let phys = PhysicalRect::from_logical_rect_f(rect, self.monitor.scale_factor)
            .clamp_to_bounds(self.base_frame.width, self.base_frame.height);
        self.doc.crop_rect = phys;
        self.tr
            .invalidate(&mut self.doc, &mut self.ocr_pending, false);
    }

    fn sync_selection_from_doc(&mut self) {
        self.scan = None;
        self.tr
            .invalidate(&mut self.doc, &mut self.ocr_pending, false);
        self.selection_rect = Some(self.doc.crop_logical_rect());
    }

    fn copy_selection_to_clipboard(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) {
        if let Some(ime) = self.ime_edit.take() {
            commit_ime_edit(ime, &mut self.doc);
        }
        match export_document_rgba(
            gpu,
            filters,
            text_engine,
            &mut self.doc,
            Some(&self.base_layer),
        ) {
            Ok(frame) => {
                if let Err(e) = default_clipboard().copy_rgba_frame(&frame) {
                    tracing::error!(error = %e, "failed to copy screenshot to clipboard");
                } else {
                    tracing::info!(
                        width = frame.width,
                        height = frame.height,
                        "copied 1:1 Retina screenshot to clipboard"
                    );
                }
                if self.auto_save_enabled {
                    self.auto_save_job = Some(AutoSaveJob {
                        kind: AutoSaveCaptureKind::Capture,
                        payload: AutoSavePayload::Frame(frame),
                        manual_save_dir: None,
                        export: self.screenshot_export,
                    });
                }
            }
            Err(e) => tracing::error!(error = %e, "offscreen GPU export failed"),
        }
    }

    fn save_selection_to_disk(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) {
        if let Some(ime) = self.ime_edit.take() {
            commit_ime_edit(ime, &mut self.doc);
        }
        match export_document_screenshot(
            gpu,
            filters,
            text_engine,
            &mut self.doc,
            Some(&self.base_layer),
            self.screenshot_export,
        ) {
            Ok(bytes) => {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let filename = default_screenshot_filename(
                    ScreenshotSaveKind::Standard,
                    u128::from(ts),
                    self.screenshot_export.format,
                );
                let byte_len = bytes.len();
                let (write_res, auto_job) = save_manual_and_build_auto_save_job(
                    &self.save_dir,
                    &filename,
                    bytes,
                    self.auto_save_enabled,
                    AutoSaveCaptureKind::Capture,
                    self.screenshot_export,
                );
                match write_res {
                    Ok(out_path) => {
                        tracing::info!(
                            path = %out_path.display(),
                            format = ?self.screenshot_export.format,
                            bytes = byte_len,
                            "saved screenshot"
                        );
                    }
                    Err(e) => {
                        tracing::error!(
                            error = %e,
                            dir = %self.save_dir.display(),
                            filename = %filename,
                            "save failed"
                        );
                    }
                }
                if let Some(job) = auto_job {
                    self.auto_save_job = Some(job);
                }
            }
            Err(e) => tracing::error!(error = %e, "offscreen screenshot export failed"),
        }
    }

    fn prepare_save_as(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if let Some(ime) = self.ime_edit.take() {
            commit_ime_edit(ime, &mut self.doc);
        }
        match export_document_screenshot(
            gpu,
            filters,
            text_engine,
            &mut self.doc,
            Some(&self.base_layer),
            self.screenshot_export,
        ) {
            Ok(bytes) => {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let default_name = default_screenshot_filename(
                    ScreenshotSaveKind::Standard,
                    u128::from(ts),
                    self.screenshot_export.format,
                );
                SessionAction::SaveAs {
                    bytes,
                    default_name,
                    export: self.screenshot_export,
                }
            }
            Err(e) => {
                tracing::error!(error = %e, "offscreen screenshot export failed for Save As");
                SessionAction::SaveAsFailed(e.to_string())
            }
        }
    }
}

/// Cursor for dragging a control handle: resize arrows for rect edges/corners.
fn handle_cursor(handle: ControlHandleKind) -> CursorIcon {
    match handle {
        ControlHandleKind::TopLeft | ControlHandleKind::BottomRight => CursorIcon::NwseResize,
        ControlHandleKind::TopRight | ControlHandleKind::BottomLeft => CursorIcon::NeswResize,
        ControlHandleKind::Top | ControlHandleKind::Bottom => CursorIcon::NsResize,
        ControlHandleKind::Left | ControlHandleKind::Right => CursorIcon::EwResize,
        ControlHandleKind::Move => CursorIcon::Move,
        ControlHandleKind::Start | ControlHandleKind::End | ControlHandleKind::ControlPoint => {
            CursorIcon::Crosshair
        }
    }
}

fn quick_copy(
    result: Result<String, String>,
    copy: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), &'static str> {
    let t = schim_core::i18n::t();
    let text = result.map_err(|e| {
        tracing::error!(error=%e,"quick OCR failed");
        t.quick_ocr_failed
    })?;
    if text.trim().is_empty() {
        tracing::warn!("quick OCR found no text");
        return Err(t.quick_ocr_empty);
    }
    copy(&text).map_err(|e| {
        tracing::error!(error=%e,"quick OCR copy failed");
        t.quick_ocr_copy_failed
    })
}

#[test]
fn quick_ocr_requires_nonempty_text_and_successful_copy() {
    let t = schim_core::i18n::t();
    assert_eq!(
        quick_copy(Err("timeout".into()), |_| panic!()),
        Err(t.quick_ocr_failed)
    );
    assert_eq!(
        quick_copy(Ok("  ".into()), |_| panic!()),
        Err(t.quick_ocr_empty)
    );
    assert_eq!(
        quick_copy(Ok("text".into()), |_| Err("busy".into())),
        Err(t.quick_ocr_copy_failed)
    );
    assert_eq!(
        quick_copy(Ok("text".into()), |s| {
            assert_eq!(s, "text");
            Ok(())
        }),
        Ok(())
    );
}
