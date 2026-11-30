//! Capture overlay state machine: window snapping, 11x11 loupe, vector editing, and native IME.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use schim_core::{
    annotation::{drag_rect_handle, rect_8_handles},
    AnnotationNode, ArrowStyle, ColorFormat, ColorRgba, ControlHandleKind, FilterRegion,
    LogicalRect, MonitorInfo, NodeId, PhysicalRect, PointF, RectF, RgbaFrame, SchimDocument,
    StrokeFillStyle, StrokePoint, TextStyle, ToolKind, WindowRectInfo,
};
use schim_pal::macos::{MacClipboard, NativeImeSession};
use schim_pal::ClipboardProvider;
use schim_render::{
    draw_capture_overlay, export_document_png, export_document_rgba, frame_to_image_brush,
    peniko, CaptureOverlayView, FilterPipelineCache, GpuContext, Scene, TextEngine,
    ToolbarButtonKind, ToolbarLayout, WindowSurface,
};
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::Window;

/// Outcome of handling a user input event inside a capture overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAction {
    None,
    Redraw,
    CloseAll,
}

#[derive(Debug, Clone)]
enum DragMode {
    None,
    Selecting { anchor: PointF },
    ResizingSelection { handle: ControlHandleKind },
    MovingSelection { last: PointF, before_crop: RectF },
    DrawingNode { node_id: NodeId, anchor: PointF },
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

struct ActiveImeEdit {
    editing_node_id: Option<NodeId>,
    origin: PointF,
    style: TextStyle,
    session: NativeImeSession,
}

/// Interactive capture & secondary-editing session bound to one display overlay window.
pub struct CaptureSession {
    pub monitor: MonitorInfo,
    pub window: Arc<Window>,
    win_surface: WindowSurface<'static>,
    doc: SchimDocument,
    base_frame: Arc<RgbaFrame>,
    base_brush: peniko::ImageBrush,
    windows_local: Vec<WindowRectInfo>,

    selection_rect: Option<RectF>,
    selection_confirmed: bool,
    hovered_window: Option<WindowRectInfo>,

    active_tool: ToolKind,
    active_color: ColorRgba,
    stroke_width: f32,
    color_format: ColorFormat,
    cursor_logical: PointF,
    toolbar_layout: ToolbarLayout,
    drag_mode: DragMode,
    ime_edit: Option<ActiveImeEdit>,
    modifiers: ModifiersState,
    last_click: Option<(Instant, PointF)>,
    save_dir: PathBuf,
    scene: Scene,
}

impl CaptureSession {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gpu: &GpuContext,
        doc_id: u64,
        monitor: MonitorInfo,
        window: Arc<Window>,
        frame: Arc<RgbaFrame>,
        all_windows: &[WindowRectInfo],
        default_color: ColorRgba,
        stroke_width: f32,
        color_format: ColorFormat,
        save_dir: PathBuf,
    ) -> Result<Self, String> {
        let phys = window.inner_size();
        let win_surface = gpu
            .create_surface_from_target(Arc::clone(&window), phys.width.max(1), phys.height.max(1))
            .map_err(|e| e.to_string())?;

        let full_crop = PhysicalRect::new(0, 0, frame.width, frame.height);
        let doc = SchimDocument::new(doc_id, Arc::clone(&frame), full_crop);
        let base_brush = frame_to_image_brush(&frame);

        let ox = monitor.logical_rect.x;
        let oy = monitor.logical_rect.y;
        let windows_local = all_windows
            .iter()
            .filter_map(|w| {
                let clipped = w.logical_rect.intersect(&monitor.logical_rect)?;
                if clipped.width < 12.0 || clipped.height < 12.0 {
                    return None;
                }
                let mut local = w.clone();
                local.logical_rect = LogicalRect::new(
                    clipped.x - ox,
                    clipped.y - oy,
                    clipped.width,
                    clipped.height,
                );
                Some(local)
            })
            .collect();

        Ok(Self {
            monitor,
            window,
            win_surface,
            doc,
            base_frame: frame,
            base_brush,
            windows_local,
            selection_rect: None,
            selection_confirmed: false,
            hovered_window: None,
            active_tool: ToolKind::Select,
            active_color: default_color,
            stroke_width,
            color_format,
            cursor_logical: PointF::new(0.0, 0.0),
            toolbar_layout: ToolbarLayout::default(),
            drag_mode: DragMode::None,
            ime_edit: None,
            modifiers: ModifiersState::empty(),
            last_click: None,
            save_dir,
            scene: Scene::new(),
        })
    }

    pub fn resize(&mut self, gpu: &GpuContext, phys_w: u32, phys_h: u32) {
        gpu.resize_surface(&mut self.win_surface, phys_w, phys_h);
    }

    pub fn render(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) {
        let resolved_filters = match filters.prepare_for_document(&self.doc, &self.base_frame) {
            Ok(f) => f,
            Err(e) => {
                tracing::error!(error = %e, "failed to prepare GPU filter brushes");
                Default::default()
            }
        };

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
            base_brush: &self.base_brush,
            filters: &resolved_filters,
            selection_rect: self.selection_rect,
            selection_confirmed: self.selection_confirmed,
            hovered_window: self.hovered_window.as_ref(),
            active_tool: self.active_tool,
            active_color: self.active_color,
            cursor_logical: self.cursor_logical,
            color_format: self.color_format,
            show_loupe,
            hidden_text_node,
        };

        self.toolbar_layout = draw_capture_overlay(&mut self.scene, &view, text_engine);
        if let Err(e) = gpu.render_scene_to_surface(
            &mut self.win_surface,
            &self.scene,
            peniko::Color::TRANSPARENT,
        ) {
            tracing::error!(error = %e, "overlay render_scene_to_surface failed");
        }
    }

    pub fn set_modifiers(&mut self, mods: ModifiersState) {
        self.modifiers = mods;
    }

    pub fn on_cursor_moved(&mut self, phys_x: f64, phys_y: f64) -> SessionAction {
        let s = f64::from(self.monitor.scale_factor.max(0.1));
        let pt = PointF::new((phys_x / s) as f32, (phys_y / s) as f32);
        self.cursor_logical = pt;

        match &mut self.drag_mode {
            DragMode::None => {
                if !self.selection_confirmed {
                    self.hovered_window = self
                        .windows_local
                        .iter()
                        .find(|w| {
                            let r = RectF::new(
                                w.logical_rect.x as f32,
                                w.logical_rect.y as f32,
                                w.logical_rect.width as f32,
                                w.logical_rect.height as f32,
                            );
                            r.contains(pt)
                        })
                        .cloned();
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
        if button == MouseButton::Right && state == ElementState::Pressed {
            if self.ime_edit.is_some() {
                self.commit_active_ime();
                return SessionAction::Redraw;
            }
            if self.selection_confirmed {
                self.selection_confirmed = false;
                self.selection_rect = None;
                self.doc.selected_node = None;
                return SessionAction::Redraw;
            }
            return SessionAction::CloseAll;
        }

        if button != MouseButton::Left {
            return SessionAction::None;
        }

        let pt = self.cursor_logical;
        match state {
            ElementState::Pressed => {
                let is_double_click = self
                    .last_click
                    .map(|(t, p)| t.elapsed().as_millis() < 350 && p.distance_to(pt) < 6.0)
                    .unwrap_or(false);
                self.last_click = Some((Instant::now(), pt));

                if self.ime_edit.is_some() {
                    self.commit_active_ime();
                }

                // 1. Check floating toolbar clicks first when confirmed
                if self.selection_confirmed {
                    if let Some(btn) = self.toolbar_layout.hit_test(pt) {
                        return self.handle_toolbar_button(btn, gpu, filters, text_engine);
                    }
                    if self.toolbar_layout.contains(pt) {
                        return SessionAction::None;
                    }
                }

                // 2. Initial selection phase
                if !self.selection_confirmed {
                    self.drag_mode = DragMode::Selecting { anchor: pt };
                    self.selection_rect = Some(RectF::new(pt.x, pt.y, 0.0, 0.0));
                    return SessionAction::Redraw;
                }

                // 3. Secondary editing phase: handle drag on selected annotation
                if let Some(sel_id) = self.doc.selected_node {
                    if let Some(node) = self.doc.get_node(sel_id).cloned() {
                        if let Some(handle) = node.hit_test_handle(pt, 8.0) {
                            self.drag_mode = DragMode::DraggingHandle {
                                node_id: sel_id,
                                handle,
                                before: node,
                            };
                            return SessionAction::Redraw;
                        }
                    }
                }

                // 4. Select tool interactions (re-edit existing nodes, double-click text, resize/copy crop)
                if self.active_tool == ToolKind::Select {
                    if let Some(hit_id) = self.doc.select_at(pt, 7.0) {
                        if is_double_click {
                            if let Some(AnnotationNode::Text { origin, content, font, .. }) =
                                self.doc.get_node(hit_id).cloned()
                            {
                                self.open_ime_overlay(Some(hit_id), origin, &content, font);
                                return SessionAction::Redraw;
                            }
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

                    if let Some(sel) = self.selection_rect {
                        let norm = sel.normalized();
                        for h in rect_8_handles(norm) {
                            if h.position.distance_to(pt) <= 8.0 {
                                self.drag_mode = DragMode::ResizingSelection { handle: h.kind };
                                return SessionAction::Redraw;
                            }
                        }
                        if norm.contains(pt) {
                            if is_double_click {
                                self.copy_selection_to_clipboard(gpu, filters, text_engine);
                                return SessionAction::CloseAll;
                            }
                            self.drag_mode = DragMode::MovingSelection {
                                last: pt,
                                before_crop: norm,
                            };
                            return SessionAction::Redraw;
                        }
                    }
                    return SessionAction::Redraw;
                }

                // 5. Drawing or placing annotations inside/near selection
                match self.active_tool {
                    ToolKind::Text => {
                        if let Some(hit_id) = self.doc.select_at(pt, 6.0) {
                            if let Some(AnnotationNode::Text { origin, content, font, .. }) =
                                self.doc.get_node(hit_id).cloned()
                            {
                                self.open_ime_overlay(Some(hit_id), origin, &content, font);
                                return SessionAction::Redraw;
                            }
                        }
                        let style = TextStyle {
                            font_size: (self.stroke_width * 4.0 + 8.0).clamp(14.0, 48.0),
                            color: self.active_color,
                            ..Default::default()
                        };
                        self.open_ime_overlay(None, pt, "", style);
                        SessionAction::Redraw
                    }
                    ToolKind::StepCounter => {
                        let radius = (self.stroke_width * 3.0 + 6.0).clamp(11.0, 24.0);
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
                        let node = create_initial_node(tool, pt, self.active_color, self.stroke_width);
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
                let mode = std::mem::replace(&mut self.drag_mode, DragMode::None);
                match mode {
                    DragMode::Selecting { anchor } => {
                        let dragged = RectF::from_points(anchor, pt);
                        if dragged.width >= 6.0 && dragged.height >= 6.0 {
                            self.selection_rect = Some(dragged);
                            self.selection_confirmed = true;
                            self.sync_crop_rect(dragged);
                        } else if let Some(win) = &self.hovered_window {
                            let r = RectF::new(
                                win.logical_rect.x as f32,
                                win.logical_rect.y as f32,
                                win.logical_rect.width as f32,
                                win.logical_rect.height as f32,
                            );
                            self.selection_rect = Some(r);
                            self.selection_confirmed = true;
                            self.sync_crop_rect(r);
                        } else {
                            self.selection_rect = None;
                        }
                        SessionAction::Redraw
                    }
                    DragMode::ResizingSelection { .. } => {
                        if let Some(sel) = self.selection_rect {
                            let phys = PhysicalRect::from_logical_rect_f(sel, self.monitor.scale_factor);
                            self.doc.set_crop_rect_recorded(phys);
                        }
                        SessionAction::Redraw
                    }
                    DragMode::MovingSelection { before_crop, .. } => {
                        if let Some(sel) = self.selection_rect {
                            if sel != before_crop {
                                let phys =
                                    PhysicalRect::from_logical_rect_f(sel, self.monitor.scale_factor);
                                self.doc.set_crop_rect_recorded(phys);
                            }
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

    pub fn on_key_input(
        &mut self,
        logical_key: &Key,
        state: ElementState,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) -> SessionAction {
        if state != ElementState::Pressed {
            return SessionAction::None;
        }

        if let Key::Named(NamedKey::Shift) = logical_key {
            self.color_format = self.color_format.next();
            return SessionAction::Redraw;
        }

        // While native NSTextView IME is active, only Esc finishes text input.
        if self.ime_edit.is_some() {
            if matches!(logical_key, Key::Named(NamedKey::Escape)) {
                self.commit_active_ime();
                return SessionAction::Redraw;
            }
            return SessionAction::None;
        }

        let cmd = self.modifiers.super_key();
        let shift = self.modifiers.shift_key();

        match logical_key {
            Key::Named(NamedKey::Escape) => {
                if self.doc.selected_node.is_some() {
                    self.doc.selected_node = None;
                    SessionAction::Redraw
                } else if self.active_tool != ToolKind::Select {
                    self.active_tool = ToolKind::Select;
                    SessionAction::Redraw
                } else {
                    SessionAction::CloseAll
                }
            }
            Key::Named(NamedKey::Enter) => {
                if self.selection_confirmed {
                    self.copy_selection_to_clipboard(gpu, filters, text_engine);
                    SessionAction::CloseAll
                } else {
                    SessionAction::None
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
                if cmd && lower == "c" && self.selection_confirmed {
                    self.copy_selection_to_clipboard(gpu, filters, text_engine);
                    return SessionAction::CloseAll;
                }
                if cmd && lower == "s" && self.selection_confirmed {
                    self.save_selection_to_disk(gpu, filters, text_engine);
                    return SessionAction::CloseAll;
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
                if !cmd && lower == "c" && !self.selection_confirmed {
                    let phys_x = (self.cursor_logical.x * self.monitor.scale_factor).round() as i32;
                    let phys_y = (self.cursor_logical.y * self.monitor.scale_factor).round() as i32;
                    let pixel = self.base_frame.sample_clamped(phys_x, phys_y);
                    let formatted = self.color_format.format(pixel);
                    if let Err(e) = MacClipboard::new().copy_text(&formatted) {
                        tracing::error!(error = %e, "failed to copy pixel color");
                    } else {
                        tracing::info!(color = %formatted, "copied picked pixel color");
                    }
                    return SessionAction::CloseAll;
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
        match btn {
            ToolbarButtonKind::Tool(t) => {
                self.active_tool = t;
                SessionAction::Redraw
            }
            ToolbarButtonKind::ColorSwatch(c) => {
                self.active_color = c;
                self.doc.set_selected_color(c);
                SessionAction::Redraw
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
            ToolbarButtonKind::Save => {
                self.save_selection_to_disk(gpu, filters, text_engine);
                SessionAction::CloseAll
            }
            ToolbarButtonKind::Copy => {
                self.copy_selection_to_clipboard(gpu, filters, text_engine);
                SessionAction::CloseAll
            }
            ToolbarButtonKind::Cancel => SessionAction::CloseAll,
        }
    }

    fn open_ime_overlay(
        &mut self,
        editing_node_id: Option<NodeId>,
        origin: PointF,
        initial_text: &str,
        style: TextStyle,
    ) {
        let box_rect = RectF::new(origin.x, origin.y, 260.0, (style.font_size * 2.5).max(48.0));
        match NativeImeSession::attach(&*self.window, box_rect, initial_text, &style) {
            Ok(session) => {
                self.ime_edit = Some(ActiveImeEdit {
                    editing_node_id,
                    origin,
                    style,
                    session,
                });
            }
            Err(e) => {
                tracing::error!(error = %e, "failed to attach NSTextView IME session");
            }
        }
    }

    fn commit_active_ime(&mut self) {
        let Some(ime) = self.ime_edit.take() else {
            return;
        };
        let committed = ime.session.finish_and_detach();
        let trimmed = committed.trim_end_matches('\n').to_string();

        if let Some(node_id) = ime.editing_node_id {
            if trimmed.trim().is_empty() {
                self.doc.remove_node(node_id);
            } else if let Some(mut existing) = self.doc.get_node(node_id).cloned() {
                if let AnnotationNode::Text { content, font, .. } = &mut existing {
                    *content = trimmed;
                    *font = ime.style;
                }
                self.doc.update_node(node_id, existing);
            }
        } else if !trimmed.trim().is_empty() {
            self.doc.add_node(AnnotationNode::Text {
                id: 0,
                origin: ime.origin,
                content: trimmed,
                font: ime.style,
                box_width: None,
            });
        }
    }

    fn sync_crop_rect(&mut self, rect: RectF) {
        let phys = PhysicalRect::from_logical_rect_f(rect, self.monitor.scale_factor)
            .clamp_to_bounds(self.base_frame.width, self.base_frame.height);
        self.doc.crop_rect = phys;
    }

    fn sync_selection_from_doc(&mut self) {
        self.selection_rect = Some(self.doc.crop_logical_rect());
    }

    fn copy_selection_to_clipboard(
        &mut self,
        gpu: &GpuContext,
        filters: &mut FilterPipelineCache,
        text_engine: &mut TextEngine,
    ) {
        self.commit_active_ime();
        match export_document_rgba(gpu, filters, text_engine, &mut self.doc) {
            Ok(frame) => {
                if let Err(e) = MacClipboard::new().copy_rgba_frame(&frame) {
                    tracing::error!(error = %e, "failed to copy screenshot to NSPasteboard");
                } else {
                    tracing::info!(
                        width = frame.width,
                        height = frame.height,
                        "copied 1:1 Retina screenshot to clipboard"
                    );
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
        self.commit_active_ime();
        match export_document_png(gpu, filters, text_engine, &mut self.doc) {
            Ok(png_bytes) => {
                if let Err(e) = fs::create_dir_all(&self.save_dir) {
                    tracing::error!(error = %e, dir = %self.save_dir.display(), "mkdir failed");
                    return;
                }
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let out_path = self.save_dir.join(format!("Schim_{ts}.png"));
                if let Err(e) = fs::write(&out_path, &png_bytes) {
                    tracing::error!(error = %e, path = %out_path.display(), "save failed");
                } else {
                    tracing::info!(path = %out_path.display(), bytes = png_bytes.len(), "saved PNG");
                }
            }
            Err(e) => tracing::error!(error = %e, "offscreen PNG export failed"),
        }
    }
}

fn create_initial_node(
    tool: ToolKind,
    anchor: PointF,
    color: ColorRgba,
    stroke_width: f32,
) -> AnnotationNode {
    match tool {
        ToolKind::Rect => AnnotationNode::Rect {
            id: 0,
            bounds: RectF::new(anchor.x, anchor.y, 0.0, 0.0),
            style: StrokeFillStyle {
                stroke_color: color,
                stroke_width,
                fill_color: None,
            },
            radius: 4.0,
        },
        ToolKind::Ellipse => AnnotationNode::Ellipse {
            id: 0,
            bounds: RectF::new(anchor.x, anchor.y, 0.0, 0.0),
            style: StrokeFillStyle {
                stroke_color: color,
                stroke_width,
                fill_color: None,
            },
        },
        ToolKind::Arrow => AnnotationNode::Arrow {
            id: 0,
            start: anchor,
            end: anchor,
            ctrl: None,
            style: ArrowStyle {
                color,
                stroke_width,
                head_size: (stroke_width * 3.5).max(12.0),
            },
        },
        ToolKind::Pen => AnnotationNode::Pen {
            id: 0,
            points: vec![StrokePoint::new(anchor.x, anchor.y, 1.0)],
            width: stroke_width,
            color,
        },
        ToolKind::Highlighter => AnnotationNode::Highlighter {
            id: 0,
            points: vec![anchor],
            width: (stroke_width * 5.0).max(16.0),
            color: color.with_alpha(96),
        },
        ToolKind::Mosaic => AnnotationNode::Mosaic {
            id: 0,
            region: FilterRegion::Rect(RectF::new(anchor.x, anchor.y, 0.0, 0.0)),
            block_size: 10,
        },
        ToolKind::Blur => AnnotationNode::Blur {
            id: 0,
            region: FilterRegion::Rect(RectF::new(anchor.x, anchor.y, 0.0, 0.0)),
            sigma: 8.0,
        },
        ToolKind::Select | ToolKind::StepCounter | ToolKind::Text => unreachable!(),
    }
}

fn update_drawing_node(node: &mut AnnotationNode, anchor: PointF, pt: PointF) {
    match node {
        AnnotationNode::Rect { bounds, .. }
        | AnnotationNode::Ellipse { bounds, .. }
        | AnnotationNode::Mosaic {
            region: FilterRegion::Rect(bounds),
            ..
        }
        | AnnotationNode::Blur {
            region: FilterRegion::Rect(bounds),
            ..
        } => {
            *bounds = RectF::from_points(anchor, pt);
        }
        AnnotationNode::Arrow { end, .. } => {
            *end = pt;
        }
        AnnotationNode::Pen { points, .. } => {
            if points
                .last()
                .map(|last| last.point().distance_to(pt) >= 1.5)
                .unwrap_or(true)
            {
                points.push(StrokePoint::new(pt.x, pt.y, 1.0));
            }
        }
        AnnotationNode::Highlighter { points, .. } => {
            if points
                .last()
                .map(|last| last.distance_to(pt) >= 2.0)
                .unwrap_or(true)
            {
                points.push(pt);
            }
        }
        _ => {}
    }
}
