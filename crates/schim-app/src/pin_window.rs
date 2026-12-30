//! Floating borderless Pin window with vector-sharp zoom, QOI+LZ4 sleep,
//! in-place secondary re-editing, and Live-Text OCR partial selection.

use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use schim_core::{
    AnnotationNode, AutoSaveCaptureKind, ColorRgba, ControlHandleKind, FilterMode, LogicalRect,
    MonitorInfo, NodeId, PointF, RectF, RgbaFrame, SchimDocument, ScreenshotExportOptions,
    ShortcutConfig, TextStyle, ToolKind, ToolStrokeWidths, WheelStepAccumulator,
};
use schim_core::{ClickButton, ClickTracker, DOUBLE_CLICK_SLOP};
use schim_core::{HotkeyBinding, MouseGesture, ShortcutSlot};
use schim_pal::platform::{default_clipboard, place_and_configure_pin_window};
use schim_render::{
    BaseDraw, BaseLayer, FilterPipelineCache, GpuContext, PIN_TOOLBAR_MIN_WIDTH, PinActionKind,
    PinOverlayLayout, PinWindowView, Scene, TextEngine, ToolbarButtonKind, WindowSurface,
    draw_pin_window, estimate_pin_toolbar_height_for, export_document_rgba,
    export_document_screenshot, peniko, pin_base_dest_phys,
};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::Window;

use crate::auto_save::{AutoSaveJob, AutoSavePayload, save_manual_and_build_auto_save_job};
use crate::editor_helpers::{
    ActiveImeEdit, commit_ime_edit, create_initial_node, open_ime_overlay, update_drawing_node,
};
use crate::hover_tooltip::{HoverTooltip, TooltipPoll};
use crate::ocr_job::{OcrDone, OcrPending, OcrRequest};
use crate::settings_window::{key_event_to_binding, shortcut_modifiers};
use crate::toolbar_input::{Navigation, ToolbarInput};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinEventOutcome {
    None,
    Redraw,
    CloseSelf,
}

#[derive(Debug, Clone)]
enum PinDragMode {
    None,
    OcrSelecting {
        anchor_doc: PointF,
    },
    DrawingNode {
        node_id: NodeId,
        anchor_doc: PointF,
    },
    DraggingHandle {
        node_id: NodeId,
        handle: ControlHandleKind,
        before: AnnotationNode,
    },
    MovingNode {
        node_id: NodeId,
        last_doc: PointF,
        before: AnnotationNode,
    },
}

/// Floating always-on-top Pin window backed by a non-destructive `SchimDocument`.
pub struct PinWindow {
    pub window: Arc<Window>,
    win_surface: WindowSurface<'static>,
    pub doc: SchimDocument,
    first_render_started: Option<Instant>,
    compression_source: Weak<RgbaFrame>,
    /// GPU copy of just the pinned region, composited under the vello layer.
    base_layer: BaseLayer,
    scale_factor: f32,
    zoom: f32,
    opacity: f64,
    has_shadow: bool,
    mouse_passthrough: bool,
    is_editing: bool,
    is_hovered: bool,
    ocr_mode: bool,
    ocr_selected_rects: Vec<RectF>,
    /// Recognition running in the background for this pin's OCR mode.
    ocr_pending: OcrPending,
    /// Recognition to start; the app takes it after each event (see `take_ocr_request`).
    ocr_request: Option<OcrRequest>,
    active_tool: ToolKind,
    filter_mode: FilterMode,
    active_color: ColorRgba,
    stroke_widths: ToolStrokeWidths,
    wheel_accum: WheelStepAccumulator,
    ocr_accurate: bool,
    cursor_view: PointF,
    layout: PinOverlayLayout,
    toolbar_input: ToolbarInput,
    drag_mode: PinDragMode,
    ime_edit: Option<ActiveImeEdit>,
    modifiers: ModifiersState,
    clicks: ClickTracker,
    save_dir: PathBuf,
    screenshot_export: ScreenshotExportOptions,
    auto_save_enabled: bool,
    auto_save_job: Option<AutoSaveJob>,
    shortcuts: ShortcutConfig,
    scene: Scene,
    /// Tooltip of the hovered button in either the action bar or the editing toolbar.
    tooltip: HoverTooltip<(Option<PinActionKind>, Option<ToolbarButtonKind>)>,
}

impl PinWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        event_loop: &ActiveEventLoop,
        gpu: &GpuContext,
        monitor: MonitorInfo,
        mut doc: SchimDocument,
        default_color: ColorRgba,
        stroke_width: f32,
        ocr_accurate: bool,
        save_dir: PathBuf,
        screenshot_export: ScreenshotExportOptions,
        auto_save_enabled: bool,
        shortcuts: ShortcutConfig,
    ) -> Result<Self, String> {
        let started = Instant::now();
        doc.selected_node = None;
        let full_frame = doc.ensure_base_frame().map_err(|e| e.to_string())?;
        // Only the pinned region goes to the GPU; it is what the window shows and what
        // filters and exports read, so the full screenshot is never needed on the GPU.
        let base_layer = BaseLayer::from_frame_region(gpu, &full_frame, doc.crop_rect)
            .map_err(|e| e.to_string())?;
        let scale_factor = full_frame.scale_factor.max(1.0);
        let crop_logical = doc.crop_logical_rect();
        drop(full_frame);

        let desktop_x = monitor.logical_rect.x + f64::from(crop_logical.x);
        let desktop_y = monitor.logical_rect.y + f64::from(crop_logical.y);
        let w = f64::from(crop_logical.width.max(40.0));
        let h = f64::from(crop_logical.height.max(40.0));

        let attrs = Window::default_attributes()
            .with_title("Schim Pin")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_visible(true)
            .with_inner_size(LogicalSize::new(w, h))
            .with_position(LogicalPosition::new(desktop_x, desktop_y));

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("failed to create pin window: {e}"))?,
        );
        let _ = place_and_configure_pin_window(
            &*window,
            Some(LogicalRect::new(desktop_x, desktop_y, w, h)),
            true,
            false,
            1.0,
        );

        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        window.request_redraw();

        Ok(Self {
            window,
            win_surface,
            first_render_started: Some(started),
            compression_source: Weak::new(),
            doc,
            base_layer,
            scale_factor,
            zoom: 1.0,
            opacity: 1.0,
            has_shadow: true,
            mouse_passthrough: false,
            is_editing: false,
            is_hovered: false,
            ocr_mode: false,
            ocr_selected_rects: Vec::new(),
            ocr_pending: OcrPending::default(),
            ocr_request: None,
            active_tool: ToolKind::Select,
            filter_mode: FilterMode::default(),
            active_color: default_color,
            stroke_widths: ToolStrokeWidths::new(stroke_width),
            wheel_accum: WheelStepAccumulator::default(),
            ocr_accurate,
            cursor_view: PointF::new(0.0, 0.0),
            layout: PinOverlayLayout::default(),
            toolbar_input: ToolbarInput::default(),
            drag_mode: PinDragMode::None,
            ime_edit: None,
            modifiers: ModifiersState::empty(),
            clicks: ClickTracker::new(
                schim_pal::platform::double_click_interval(),
                DOUBLE_CLICK_SLOP,
            ),
            save_dir,
            screenshot_export,
            auto_save_enabled,
            auto_save_job: None,
            shortcuts,
            scene: Scene::new(),
            tooltip: HoverTooltip::default(),
        })
    }

    /// Schedule each immutable CPU allocation once, including frames restored for OCR.
    pub fn next_compression_source(&mut self) -> Option<Arc<RgbaFrame>> {
        if self.first_render_started.is_some() {
            return None;
        }
        let frame = self.doc.base_frame.active_frame()?;
        if self.compression_source.as_ptr() == Arc::as_ptr(frame) {
            return None;
        }
        self.compression_source = Arc::downgrade(frame);
        Some(Arc::clone(frame))
    }

    pub fn set_runtime_prefs(
        &mut self,
        ocr_accurate: bool,
        save_dir: PathBuf,
        screenshot_export: ScreenshotExportOptions,
        auto_save_enabled: bool,
        shortcuts: ShortcutConfig,
    ) {
        self.ocr_accurate = ocr_accurate;
        self.save_dir = save_dir;
        self.screenshot_export = screenshot_export;
        self.auto_save_enabled = auto_save_enabled;
        if self.shortcuts != shortcuts {
            self.clicks.reset();
            self.shortcuts = shortcuts;
        }
    }

    pub fn take_auto_save_job(&mut self) -> Option<AutoSaveJob> {
        self.auto_save_job.take()
    }

    pub fn set_mouse_passthrough(&mut self, enabled: bool) {
        self.mouse_passthrough = enabled;
        let _ = place_and_configure_pin_window(
            &*self.window,
            None,
            self.has_shadow,
            enabled,
            self.opacity,
        );
        self.window.request_redraw();
    }

    pub fn resize_surface(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
    }

    pub fn refresh_controls(&self) {
        if self.is_editing || self.is_hovered || self.ocr_mode {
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
        text_engine: &mut TextEngine,
        theme: schim_core::ThemeMode,
    ) {
        // Filters run on the pin's GPU layer, so the compressed CPU frame stays compressed.
        let resolved_filters = if self.has_filter_nodes() {
            filters
                .prepare_for_document(&self.doc, &self.base_layer)
                .unwrap_or_else(|e| {
                    tracing::error!(error = %e, "failed to prepare pin GPU filters");
                    Default::default()
                })
        } else {
            filters.release_layer(self.base_layer.id());
            Default::default()
        };

        let (img_w, img_h) = self.image_logical_size();
        let (vp_w, vp_h) = self.viewport_logical_size();
        let hidden_text_node = self.ime_edit.as_ref().and_then(|e| e.editing_node_id);

        let view = PinWindowView {
            viewport_logical: (vp_w, vp_h),
            image_logical: (img_w, img_h),
            zoom: self.zoom,
            scale_factor: self.scale_factor,
            doc: &self.doc,
            filters: &resolved_filters,
            is_editing: self.is_editing,
            is_hovered: self.is_hovered,
            hover_point: self.is_hovered.then_some(self.cursor_view),
            ocr_mode: self.ocr_mode,
            ocr_selected_rects: &self.ocr_selected_rects,
            active_tool: self.active_tool,
            filter_mode: self.filter_mode,
            active_color: self.active_color,
            stroke_width: self.active_stroke_width(),
            hidden_text_node,
            toolbar_controls: self.toolbar_input.view(
                theme,
                &self.window,
                self.is_editing || self.is_hovered || self.ocr_mode,
            ),
            show_tooltip: self.is_hovered && self.tooltip.is_visible(),
            shortcuts: &self.shortcuts,
        };

        self.layout = draw_pin_window(&mut self.scene, &view, text_engine);
        if self.toolbar_input.sync(&self.layout.toolbar) {
            self.window.request_redraw();
        }
        let (dest, src) =
            pin_base_dest_phys(&view, self.base_layer.width(), self.base_layer.height());
        let base = BaseDraw {
            layer: &self.base_layer,
            dest,
            src,
        };
        if let Err(e) = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            peniko::Color::TRANSPARENT,
            Some(base),
        ) {
            tracing::error!(error = %e, "pin render failed");
        } else if let Some(started) = self.first_render_started.take() {
            tracing::debug!(
                elapsed_us = started.elapsed().as_micros() as u64,
                "first pin render returned"
            );
        }
    }

    /// Identity of this pin's GPU base layer, for releasing its filter passes on close.
    pub fn base_layer_id(&self) -> u64 {
        self.base_layer.id()
    }

    pub fn set_modifiers(&mut self, mods: ModifiersState) {
        if self.modifiers != mods {
            self.clicks.reset();
            self.modifiers = mods;
        }
    }

    pub fn focus_lost(&mut self) {
        if self.toolbar_input.dismiss() {
            self.refresh_controls();
        }
        self.clicks.reset();
        self.modifiers = ModifiersState::empty();
    }

    pub fn set_hovered(&mut self, hovered: bool) -> PinEventOutcome {
        if !hovered {
            self.clicks.reset();
            self.tooltip.set_hovered(None, Instant::now());
        }
        if self.is_hovered != hovered {
            self.is_hovered = hovered;
            PinEventOutcome::Redraw
        } else {
            PinEventOutcome::None
        }
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> PinEventOutcome {
        let lost_focus = self.toolbar_input.controls.focus.take().is_some();
        let outcome = self.handle_cursor_moved(phys_x, phys_y);
        let hovered = match self.drag_mode {
            PinDragMode::None => Some(self.layout.hover_target(self.cursor_view))
                .filter(|target| *target != (None, None)),
            _ => None,
        };
        let hid_tooltip = self.tooltip.set_hovered(hovered, Instant::now());
        match outcome {
            PinEventOutcome::None if hid_tooltip || lost_focus => PinEventOutcome::Redraw,
            outcome => outcome,
        }
    }

    /// Advances the button tooltip's hover delay; see [`HoverTooltip::poll`].
    pub fn poll_tooltip(&mut self, now: Instant) -> TooltipPoll {
        self.tooltip.poll(now)
    }

    fn handle_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> PinEventOutcome {
        let s = f64::from(self.scale_factor.max(0.1));
        let pt_view = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
        let hover_changed =
            self.layout.hover_target(self.cursor_view) != self.layout.hover_target(pt_view);
        self.cursor_view = pt_view;
        let pt_doc = self.view_to_doc(pt_view);

        let brush_preview = self.is_editing
            && !self.ocr_mode
            && matches!(
                self.active_tool,
                ToolKind::Pen | ToolKind::Highlighter | ToolKind::Mosaic | ToolKind::Blur
            )
            && (self.filter_mode == FilterMode::Brush
                || matches!(self.active_tool, ToolKind::Pen | ToolKind::Highlighter));

        match &mut self.drag_mode {
            // Idle moves only repaint when the button highlight or brush cursor moves.
            PinDragMode::None if hover_changed || brush_preview => PinEventOutcome::Redraw,
            PinDragMode::None => PinEventOutcome::None,
            PinDragMode::OcrSelecting { anchor_doc } => {
                if let Some(ocr_doc) = &self.doc.ocr_cache {
                    let (_, rects) = ocr_doc.extract_selection(*anchor_doc, pt_doc);
                    self.ocr_selected_rects = rects;
                }
                PinEventOutcome::Redraw
            }
            PinDragMode::DrawingNode {
                node_id,
                anchor_doc,
            } => {
                let id = *node_id;
                let anchor = *anchor_doc;
                if let Some(node) = self.doc.get_node_mut(id) {
                    update_drawing_node(node, anchor, pt_doc);
                }
                PinEventOutcome::Redraw
            }
            PinDragMode::DraggingHandle {
                node_id, handle, ..
            } => {
                let id = *node_id;
                let h = *handle;
                if let Some(node) = self.doc.get_node_mut(id) {
                    node.apply_handle_drag(h, pt_doc);
                }
                PinEventOutcome::Redraw
            }
            PinDragMode::MovingNode {
                node_id, last_doc, ..
            } => {
                let id = *node_id;
                let dx = pt_doc.x - last_doc.x;
                let dy = pt_doc.y - last_doc.y;
                *last_doc = pt_doc;
                if let Some(node) = self.doc.get_node_mut(id) {
                    node.translate(dx, dy);
                }
                PinEventOutcome::Redraw
            }
        }
    }

    fn active_stroke_width(&self) -> f32 {
        self.stroke_widths.width_for(self.active_tool)
    }

    pub fn on_mouse_wheel(&mut self, delta: MouseScrollDelta) -> PinEventOutcome {
        if self.toolbar_input.controls.expanded {
            return PinEventOutcome::None;
        }
        // Keep Pin canvas wheel gestures intact (zoom, Alt+wheel opacity); only adjust
        // stroke width when scrolling directly over the editing toolbar for a thickness tool.
        if self.is_editing
            && !self.ocr_mode
            && self.ime_edit.is_none()
            && !self.modifiers.alt_key()
            && self.active_tool.supports_stroke_width(self.filter_mode)
            && self.layout.toolbar.contains(self.cursor_view)
        {
            let steps = match delta {
                MouseScrollDelta::LineDelta(_, y) => self.wheel_accum.push_line_delta(y),
                MouseScrollDelta::PixelDelta(pos) => {
                    self.wheel_accum.push_pixel_delta(pos.y, self.scale_factor)
                }
            };
            if steps != 0
                && self
                    .stroke_widths
                    .step_for(self.active_tool, self.filter_mode, steps)
                    .is_some()
            {
                return PinEventOutcome::Redraw;
            }
            return PinEventOutcome::None;
        }

        let dy = match delta {
            MouseScrollDelta::LineDelta(_, y) => y * 12.0,
            MouseScrollDelta::PixelDelta(pos) => pos.y as f32 * 0.25,
        };
        if dy.abs() < 0.01 {
            return PinEventOutcome::None;
        }
        if self.modifiers.alt_key() {
            self.opacity = (self.opacity + f64::from(dy) * 0.008).clamp(0.15, 1.0);
            let _ = place_and_configure_pin_window(
                &*self.window,
                None,
                self.has_shadow,
                self.mouse_passthrough,
                self.opacity,
            );
            return PinEventOutcome::None;
        }

        let factor = if dy > 0.0 { 1.06 } else { 1.0 / 1.06 };
        let new_zoom = (self.zoom * factor).clamp(0.25, 4.0);
        if (new_zoom - self.zoom).abs() > 0.001 {
            self.zoom = new_zoom;
            self.sync_window_size();
            return PinEventOutcome::Redraw;
        }
        PinEventOutcome::None
    }

    pub fn on_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> PinEventOutcome {
        let mut hid_tooltip = false;
        if state == ElementState::Pressed {
            hid_tooltip = self.tooltip.dismiss();
            hid_tooltip |= self.toolbar_input.controls.focus.take().is_some();
            if self.toolbar_input.outside_press(
                &self.layout.toolbar,
                self.cursor_view,
                button == MouseButton::Left,
            ) {
                self.clicks.reset();
                return PinEventOutcome::Redraw;
            }
            hid_tooltip |= self.toolbar_input.controls.expanded;
        }
        match self.handle_mouse_input(state, button, gpu, filters, text_engine) {
            PinEventOutcome::None if hid_tooltip => PinEventOutcome::Redraw,
            outcome => outcome,
        }
    }

    fn handle_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> PinEventOutcome {
        if state == ElementState::Released {
            self.clicks.release(self.cursor_view);
        }
        if state == ElementState::Pressed
            && matches!(button, MouseButton::Middle | MouseButton::Right)
        {
            let pt = self.cursor_view;
            if self.ime_edit.is_some()
                || self.ocr_mode
                || !matches!(self.drag_mode, PinDragMode::None)
                || (self.is_editing && self.layout.toolbar.contains(pt))
                || (!self.is_editing && self.layout.hit_test_action(pt).is_some())
            {
                self.clicks.reset();
                return PinEventOutcome::None;
            }
            let click = if button == MouseButton::Middle {
                ClickButton::Middle
            } else {
                ClickButton::Right
            };
            let double = self.clicks.press(click, Instant::now(), pt);
            let gesture = match (click, double) {
                (ClickButton::Middle, false) => MouseGesture::MiddleClick,
                (ClickButton::Middle, true) => MouseGesture::DoubleMiddleClick,
                (ClickButton::Right, true) => MouseGesture::DoubleRightClick,
                _ => return PinEventOutcome::None,
            };
            if let Some(action) = self.pin_gesture(gesture) {
                return self.apply_pin_action(action);
            }
        }
        if button != MouseButton::Left {
            return PinEventOutcome::None;
        }

        let pt_view = self.cursor_view;
        let pt_doc = self.view_to_doc(pt_view);

        match state {
            ElementState::Pressed => {
                let is_double_click = self
                    .clicks
                    .press(ClickButton::Left, Instant::now(), pt_view);
                if let Some(ime) = self.ime_edit.take() {
                    commit_ime_edit(ime, &mut self.doc);
                }

                // 1. Live-Text OCR selection takes priority when enabled
                if self.ocr_mode {
                    self.clicks.reset();
                    if self.is_editing
                        && let Some(btn) = self.layout.toolbar.hit_test(pt_view)
                    {
                        return self.handle_toolbar_button(btn, gpu, filters, text_engine);
                    }
                    self.drag_mode = PinDragMode::OcrSelecting { anchor_doc: pt_doc };
                    self.ocr_selected_rects.clear();
                    return PinEventOutcome::Redraw;
                }

                // 2. Viewing mode interactions
                if !self.is_editing {
                    if let Some(act) = self.layout.hit_test_action(pt_view) {
                        self.clicks.reset();
                        return match act {
                            PinActionKind::EditToggle => {
                                self.enter_editing_mode();
                                PinEventOutcome::Redraw
                            }
                            PinActionKind::OcrToggle => {
                                self.toggle_ocr_mode();
                                PinEventOutcome::Redraw
                            }
                            PinActionKind::PassthroughToggle => {
                                self.set_mouse_passthrough(true);
                                PinEventOutcome::Redraw
                            }
                            PinActionKind::Copy => {
                                self.copy_to_clipboard(gpu, filters, text_engine);
                                PinEventOutcome::None
                            }
                            PinActionKind::Close => PinEventOutcome::CloseSelf,
                        };
                    }
                    if is_double_click
                        && let Some(action) = self.pin_gesture(MouseGesture::DoubleLeftClick)
                    {
                        return self.apply_pin_action(action);
                    }
                    let _ = self.window.drag_window();
                    return PinEventOutcome::None;
                }

                // 3. Editing mode toolbar hit-test
                if let Some(btn) = self.layout.toolbar.hit_test(pt_view) {
                    self.clicks.reset();
                    return self.handle_toolbar_button(btn, gpu, filters, text_engine);
                }
                if self.layout.toolbar.contains(pt_view) {
                    self.clicks.reset();
                    return PinEventOutcome::None;
                }

                // 4. Editing mode vector handle drag
                if let Some(sel_id) = self.doc.selected_node
                    && let Some(node) = self.doc.get_node(sel_id).cloned()
                    && let Some(handle) = node.hit_test_handle(pt_doc, 8.0 / self.zoom)
                {
                    self.drag_mode = PinDragMode::DraggingHandle {
                        node_id: sel_id,
                        handle,
                        before: node,
                    };
                    return PinEventOutcome::Redraw;
                }

                if self.active_tool == ToolKind::Select {
                    if let Some(hit_id) = self.doc.select_at(pt_doc, 7.0 / self.zoom) {
                        if is_double_click
                            && let Some(AnnotationNode::Text {
                                origin,
                                content,
                                font,
                                ..
                            }) = self.doc.get_node(hit_id).cloned()
                        {
                            self.open_ime_at(Some(hit_id), origin, &content, font);
                            return PinEventOutcome::Redraw;
                        }
                        if let Some(node) = self.doc.get_node(hit_id).cloned() {
                            self.drag_mode = PinDragMode::MovingNode {
                                node_id: hit_id,
                                last_doc: pt_doc,
                                before: node,
                            };
                        }
                        return PinEventOutcome::Redraw;
                    }
                    self.doc.selected_node = None;
                    let _ = self.window.drag_window();
                    return PinEventOutcome::Redraw;
                }

                match self.active_tool {
                    ToolKind::Text => {
                        if let Some(hit_id) = self.doc.select_at(pt_doc, 6.0 / self.zoom)
                            && let Some(AnnotationNode::Text {
                                origin,
                                content,
                                font,
                                ..
                            }) = self.doc.get_node(hit_id).cloned()
                        {
                            self.open_ime_at(Some(hit_id), origin, &content, font);
                            return PinEventOutcome::Redraw;
                        }
                        let stroke_w = self.active_stroke_width();
                        let style = TextStyle {
                            font_size: (stroke_w * 4.0 + 8.0).clamp(14.0, 48.0),
                            color: self.active_color,
                            ..Default::default()
                        };
                        self.open_ime_at(None, pt_doc, "", style);
                        PinEventOutcome::Redraw
                    }
                    ToolKind::StepCounter => {
                        let radius = (self.active_stroke_width() * 3.0 + 6.0).clamp(11.0, 24.0);
                        self.doc.add_node(AnnotationNode::StepCounter {
                            id: 0,
                            center: pt_doc,
                            index: 0,
                            radius,
                            color: self.active_color,
                        });
                        PinEventOutcome::Redraw
                    }
                    tool => {
                        let node = create_initial_node(
                            tool,
                            pt_doc,
                            self.active_color,
                            self.active_stroke_width(),
                            self.filter_mode,
                        );
                        let id = self.doc.add_node(node);
                        self.drag_mode = PinDragMode::DrawingNode {
                            node_id: id,
                            anchor_doc: pt_doc,
                        };
                        PinEventOutcome::Redraw
                    }
                }
            }
            ElementState::Released => {
                let mode = std::mem::replace(&mut self.drag_mode, PinDragMode::None);
                match mode {
                    PinDragMode::OcrSelecting { anchor_doc } => {
                        if let Some(ocr_doc) = &self.doc.ocr_cache {
                            let (txt, rects) = ocr_doc.extract_selection(anchor_doc, pt_doc);
                            self.ocr_selected_rects = rects;
                            if !txt.trim().is_empty() {
                                let _ = default_clipboard().copy_text(&txt);
                                tracing::info!(
                                    chars = txt.chars().count(),
                                    "copied Live-Text selection from Pin"
                                );
                            }
                        }
                        PinEventOutcome::Redraw
                    }
                    PinDragMode::DraggingHandle {
                        node_id, before, ..
                    }
                    | PinDragMode::MovingNode {
                        node_id, before, ..
                    } => {
                        self.doc.commit_node_edit(node_id, before);
                        PinEventOutcome::Redraw
                    }
                    PinDragMode::DrawingNode { node_id, .. } => {
                        if let Some(node) = self.doc.get_node(node_id) {
                            let b = node.bounding_rect();
                            if b.width < 2.0 && b.height < 2.0 {
                                self.doc.remove_node(node_id);
                            }
                        }
                        PinEventOutcome::Redraw
                    }
                    PinDragMode::None => PinEventOutcome::None,
                }
            }
        }
    }

    pub fn on_key_input(
        &mut self,
        event: &KeyEvent,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> PinEventOutcome {
        if event.state != ElementState::Pressed {
            return PinEventOutcome::None;
        }
        let logical_key = &event.logical_key;
        if let Some(ime) = self.ime_edit.take() {
            if matches!(logical_key, Key::Named(NamedKey::Escape)) {
                commit_ime_edit(ime, &mut self.doc);
                return PinEventOutcome::Redraw;
            }
            self.ime_edit = Some(ime);
            return PinEventOutcome::None;
        }

        let pressed_binding = key_event_to_binding(event.physical_key, self.modifiers);
        let shortcut = pressed_binding.and_then(|binding| self.shortcuts.pin_action_for(binding));
        if self.is_editing && matches!(self.drag_mode, PinDragMode::None) {
            let bound = shortcut.is_some() || pressed_binding == Some(self.shortcuts.local_ocr);
            match self.toolbar_input.key(
                logical_key,
                self.modifiers,
                event.repeat,
                bound,
                &self.layout.toolbar,
            ) {
                Navigation::Pass => {}
                Navigation::Redraw => {
                    self.tooltip.dismiss();
                    return PinEventOutcome::Redraw;
                }
                Navigation::Activate(kind) => {
                    self.tooltip.dismiss();
                    return match self.handle_toolbar_button(kind, gpu, filters, text_engine) {
                        PinEventOutcome::None => PinEventOutcome::Redraw,
                        action => action,
                    };
                }
            }
        }
        if let Some(action) = shortcut {
            self.toolbar_input.dismiss();
            return self.apply_pin_action(action);
        }
        if pressed_binding == Some(self.shortcuts.local_ocr) {
            self.toolbar_input.dismiss();
            self.toggle_ocr_mode();
            return PinEventOutcome::Redraw;
        }

        let cmd = crate::settings_window::primary_modifier(self.modifiers);
        let shift = self.modifiers.shift_key();

        match logical_key {
            Key::Named(NamedKey::Escape) => {
                if self.ocr_mode || self.ocr_pending.is_waiting() {
                    self.exit_ocr_mode();
                    PinEventOutcome::Redraw
                } else if self.is_editing {
                    if self.doc.selected_node.is_some() {
                        self.doc.selected_node = None;
                    } else {
                        self.exit_editing_mode();
                    }
                    PinEventOutcome::Redraw
                } else {
                    PinEventOutcome::CloseSelf
                }
            }
            Key::Named(NamedKey::Space) if !self.is_editing => {
                self.enter_editing_mode();
                PinEventOutcome::Redraw
            }
            Key::Named(NamedKey::Backspace | NamedKey::Delete) if self.is_editing => {
                if let Some(sel_id) = self.doc.selected_node {
                    self.doc.remove_node(sel_id);
                    PinEventOutcome::Redraw
                } else {
                    PinEventOutcome::None
                }
            }
            Key::Character(ch) => {
                let lower = ch.to_ascii_lowercase();
                if cmd && lower == "c" {
                    self.copy_to_clipboard(gpu, filters, text_engine);
                    return PinEventOutcome::None;
                }
                if is_pin_save_shortcut(cmd, shift, &lower) {
                    self.save_to_disk(gpu, filters, text_engine);
                    return PinEventOutcome::None;
                }
                if cmd && lower == "z" && self.is_editing {
                    if shift {
                        self.doc.redo();
                    } else {
                        self.doc.undo();
                    }
                    return PinEventOutcome::Redraw;
                }
                if !cmd && lower == "s" {
                    self.has_shadow = !self.has_shadow;
                    let _ = place_and_configure_pin_window(
                        &*self.window,
                        None,
                        self.has_shadow,
                        self.mouse_passthrough,
                        self.opacity,
                    );
                    return PinEventOutcome::None;
                }
                PinEventOutcome::None
            }
            _ => PinEventOutcome::None,
        }
    }

    fn handle_toolbar_button(
        &mut self,
        btn: ToolbarButtonKind,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> PinEventOutcome {
        if btn != ToolbarButtonKind::More {
            self.toolbar_input.dismiss();
        }
        self.clicks.reset();
        match btn {
            ToolbarButtonKind::More => {
                self.toolbar_input.toggle();
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::Watermark => {
                self.exit_ocr_mode();
                self.active_tool = ToolKind::Select;
                let (pt, style) = crate::editor_helpers::watermark(
                    self.doc.crop_logical_rect(),
                    self.active_color,
                );
                self.open_ime_at(None, pt, schim_core::i18n::t().watermark_sample, style);
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::Tool(t) => {
                self.exit_ocr_mode();
                self.active_tool = t;
                self.wheel_accum.reset();
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::FilterMode(mode) => {
                self.filter_mode = mode;
                self.wheel_accum.reset();
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::ColorSwatch(c) => {
                self.active_color = c;
                self.doc.set_selected_color(c);
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::StrokeDecrease => {
                if self
                    .stroke_widths
                    .step_for(self.active_tool, self.filter_mode, -1)
                    .is_some()
                {
                    PinEventOutcome::Redraw
                } else {
                    PinEventOutcome::None
                }
            }
            ToolbarButtonKind::StrokeIndicator => PinEventOutcome::None,
            ToolbarButtonKind::StrokeIncrease => {
                if self
                    .stroke_widths
                    .step_for(self.active_tool, self.filter_mode, 1)
                    .is_some()
                {
                    PinEventOutcome::Redraw
                } else {
                    PinEventOutcome::None
                }
            }
            ToolbarButtonKind::Undo => {
                self.doc.undo();
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::Redo => {
                self.doc.redo();
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::Ocr => {
                self.toggle_ocr_mode();
                PinEventOutcome::Redraw
            }
            ToolbarButtonKind::Save => {
                self.save_to_disk(gpu, filters, text_engine);
                PinEventOutcome::None
            }
            ToolbarButtonKind::Copy => {
                self.copy_to_clipboard(gpu, filters, text_engine);
                PinEventOutcome::None
            }
            ToolbarButtonKind::Cancel => {
                self.exit_editing_mode();
                PinEventOutcome::Redraw
            }
            _ => PinEventOutcome::None,
        }
    }

    fn pin_gesture(&self, gesture: MouseGesture) -> Option<ShortcutSlot> {
        self.shortcuts.pin_action_for(HotkeyBinding::mouse(
            shortcut_modifiers(self.modifiers),
            gesture,
        ))
    }

    fn apply_pin_action(&mut self, action: ShortcutSlot) -> PinEventOutcome {
        self.clicks.reset();
        match action {
            ShortcutSlot::LocalClosePin => PinEventOutcome::CloseSelf,
            ShortcutSlot::LocalPassthrough => {
                self.set_mouse_passthrough(!self.mouse_passthrough);
                PinEventOutcome::Redraw
            }
            ShortcutSlot::LocalEditPin => {
                if self.is_editing {
                    self.exit_editing_mode();
                } else {
                    self.enter_editing_mode();
                }
                PinEventOutcome::Redraw
            }
            _ => PinEventOutcome::None,
        }
    }

    fn enter_editing_mode(&mut self) {
        if self.is_editing {
            return;
        }
        self.is_editing = true;
        self.exit_ocr_mode();
        self.sync_window_size();
    }

    fn exit_editing_mode(&mut self) {
        if let Some(ime) = self.ime_edit.take() {
            commit_ime_edit(ime, &mut self.doc);
        }
        self.toolbar_input.dismiss();
        self.is_editing = false;
        self.doc.selected_node = None;
        self.sync_window_size();
    }

    /// Enters OCR mode, recognizing the pin first unless it is cached. Pressing again
    /// while recognition runs cancels the wait.
    fn toggle_ocr_mode(&mut self) {
        if self.ocr_mode || self.ocr_pending.is_waiting() {
            self.exit_ocr_mode();
            return;
        }
        if self.doc.ocr_cache.is_some() {
            self.enter_ocr_mode();
            return;
        }
        let ticket = self.ocr_pending.begin();
        let target = self.window.id();
        match OcrRequest::from_doc(&mut self.doc, self.ocr_accurate, target, ticket) {
            Ok(request) => self.ocr_request = Some(request),
            Err(e) => {
                self.ocr_pending.cancel();
                tracing::error!(error = %e, "failed to prepare pin OCR frame");
            }
        }
    }

    fn exit_ocr_mode(&mut self) {
        self.ocr_mode = false;
        self.ocr_selected_rects.clear();
        self.ocr_pending.cancel();
    }

    /// Copies the cached recognition and switches to Live-Text selection.
    fn enter_ocr_mode(&mut self) {
        if let Some(ocr_doc) = &self.doc.ocr_cache {
            let full_text = ocr_doc.merged_text();
            if !full_text.trim().is_empty() {
                let _ = default_clipboard().copy_text(&full_text);
                tracing::info!(
                    lines = ocr_doc.lines.len(),
                    "Pin OCR recognized and copied text to clipboard"
                );
            }
            self.ocr_mode = true;
        }
    }

    /// The recognition this pin asked for during the last event, if any.
    pub fn take_ocr_request(&mut self) -> Option<OcrRequest> {
        self.ocr_request.take()
    }

    /// Applies a background recognition, unless the user moved on since asking for it.
    pub fn on_ocr_done(&mut self, done: OcrDone) -> PinEventOutcome {
        if !self.ocr_pending.finish(done.ticket) || done.crop != self.doc.crop_rect {
            return PinEventOutcome::None;
        }
        match done.result {
            Ok(ocr_doc) => {
                self.doc.ocr_cache = Some(Arc::new(ocr_doc));
                self.enter_ocr_mode();
                PinEventOutcome::Redraw
            }
            Err(e) => {
                tracing::error!(error = %e, "Pin Vision OCR failed");
                PinEventOutcome::None
            }
        }
    }

    fn open_ime_at(
        &mut self,
        node_id: Option<NodeId>,
        origin_doc: PointF,
        initial_text: &str,
        style: TextStyle,
    ) {
        let crop_logical = self.doc.crop_logical_rect();
        let vx = (origin_doc.x - crop_logical.x) * self.zoom;
        let vy = (origin_doc.y - crop_logical.y) * self.zoom;
        let font_view = style.font_size * self.zoom;
        let view_rect = RectF::new(vx, vy, 240.0, (font_view * 2.5).max(44.0));
        self.ime_edit = open_ime_overlay(
            &self.window,
            view_rect,
            node_id,
            origin_doc,
            initial_text,
            style,
            font_view,
        );
    }

    fn image_logical_size(&self) -> (f32, f32) {
        let crop = self.doc.crop_logical_rect();
        (
            (crop.width * self.zoom).max(40.0),
            (crop.height * self.zoom).max(40.0),
        )
    }

    fn viewport_logical_size(&self) -> (f32, f32) {
        let (img_w, img_h) = self.image_logical_size();
        if self.is_editing {
            let w = img_w.max(PIN_TOOLBAR_MIN_WIDTH);
            let h = img_h
                + estimate_pin_toolbar_height_for(w, self.active_tool, self.filter_mode)
                + 12.0;
            (w, h)
        } else {
            (img_w, img_h)
        }
    }

    fn sync_window_size(&self) {
        let (w, h) = self.viewport_logical_size();
        let _ = self
            .window
            .request_inner_size(LogicalSize::new(f64::from(w), f64::from(h)));
    }

    fn view_to_doc(&self, pt_view: PointF) -> PointF {
        let crop = self.doc.crop_logical_rect();
        PointF::new(
            crop.x + pt_view.x / self.zoom.max(0.1),
            crop.y + pt_view.y / self.zoom.max(0.1),
        )
    }

    fn has_filter_nodes(&self) -> bool {
        self.doc.annotations.iter().any(|n| {
            matches!(
                n,
                AnnotationNode::Mosaic { .. } | AnnotationNode::Blur { .. }
            )
        })
    }

    fn copy_to_clipboard(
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
                let _ = default_clipboard().copy_rgba_frame(&frame);
                tracing::info!(
                    width = frame.width,
                    height = frame.height,
                    "copied Pin image to clipboard"
                );
                if self.auto_save_enabled {
                    self.auto_save_job = Some(AutoSaveJob {
                        kind: AutoSaveCaptureKind::Pin,
                        payload: AutoSavePayload::Frame(frame),
                        manual_save_dir: None,
                        export: self.screenshot_export,
                    });
                }
            }
            Err(e) => tracing::error!(error = %e, "Pin export failed"),
        }
    }

    fn save_to_disk(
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
                let ext = self.screenshot_export.format.extension();
                let filename = format!("Schim_Pin_{ts}.{ext}");
                let (write_res, auto_job) = save_manual_and_build_auto_save_job(
                    &self.save_dir,
                    &filename,
                    bytes,
                    self.auto_save_enabled,
                    AutoSaveCaptureKind::Pin,
                    self.screenshot_export,
                );
                match write_res {
                    Ok(out_path) => {
                        tracing::info!(
                            path = %out_path.display(),
                            format = ?self.screenshot_export.format,
                            "saved Pin screenshot"
                        );
                    }
                    Err(e) => {
                        tracing::error!(
                            error = %e,
                            dir = %self.save_dir.display(),
                            filename = %filename,
                            "Pin save failed"
                        );
                    }
                }
                if let Some(job) = auto_job {
                    self.auto_save_job = Some(job);
                }
            }
            Err(e) => tracing::error!(error = %e, "Pin screenshot export failed"),
        }
    }
}

fn is_pin_save_shortcut(cmd: bool, shift: bool, lower: &str) -> bool {
    cmd && !shift && lower == "s"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_save_shortcut_excludes_shift_modifier() {
        assert!(is_pin_save_shortcut(true, false, "s"));
        assert!(!is_pin_save_shortcut(true, true, "s"));
        assert!(!is_pin_save_shortcut(false, false, "s"));
    }
}
