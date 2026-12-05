//! Renderers for Live-Text OCR overlay, vector-sharp Pin windows, and Recording HUD.

use schim_core::i18n;
use schim_core::{
    ColorRgba, FilterMode, NodeId, OcrDocument, PointF, RectF, SchimDocument, ShortcutConfig,
    ToolKind, filter_brush_radius,
};
use vello::Scene;
use vello::kurbo::{Affine, Circle, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

use crate::canvas::{draw_annotations, draw_brush_cursor_ring, to_kurbo_rect};
use crate::filters::ResolvedFilters;
use crate::text::TextEngine;
use crate::toolbar::{
    ToolbarButtonKind, ToolbarLayout, ToolbarState, draw_pin_action_bar, draw_pin_editing_toolbar,
};
use crate::tooltip::{ToolbarSurface, draw_tooltip, pin_action_tooltip, toolbar_tooltip};

/// Draws recognized OCR line bounding highlights, active drag-selection highlights, and hint pill.
pub fn draw_ocr_overlay(
    scene: &mut Scene,
    ocr_doc: &OcrDocument,
    selected_rects: &[RectF],
    text_engine: &mut TextEngine,
    doc_to_phys: Affine,
    ui_logical_to_phys: Affine,
    viewport_logical: (f32, f32),
) {
    let line_fill = Color::from_rgba8(56, 189, 248, 30);
    let line_stroke = Color::from_rgba8(56, 189, 248, 125);
    for line in &ocr_doc.lines {
        let r = to_kurbo_rect(line.quad.bounding_rect());
        scene.fill(Fill::NonZero, doc_to_phys, line_fill, None, &r);
        scene.stroke(&Stroke::new(1.0), doc_to_phys, line_stroke, None, &r);
    }

    let sel_fill = Color::from_rgba8(59, 130, 246, 115);
    for r in selected_rects {
        let kr = to_kurbo_rect(*r);
        scene.fill(Fill::NonZero, doc_to_phys, sel_fill, None, &kr);
    }

    let hint = if ocr_doc.is_empty() {
        i18n::t().ocr_hint_empty
    } else {
        i18n::t().ocr_hint_live
    };
    let (tw, _) = text_engine.measure_text(hint, 11.0, None);
    let pill_w = tw + 16.0;
    let px = (viewport_logical.0 - pill_w - 10.0).max(8.0);
    let py = 8.0f32;
    let pill = RoundedRect::new(
        f64::from(px),
        f64::from(py),
        f64::from(px + pill_w),
        f64::from(py + 22.0),
        6.0,
    );
    scene.fill(
        Fill::NonZero,
        ui_logical_to_phys,
        Color::from_rgba8(24, 24, 27, 225),
        None,
        &pill,
    );
    text_engine.draw_text(
        scene,
        hint,
        PointF::new(px + 8.0, py + 4.0),
        11.0,
        ColorRgba::WHITE,
        None,
        ui_logical_to_phys,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinActionKind {
    EditToggle,
    OcrToggle,
    PassthroughToggle,
    Copy,
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct PinOverlayLayout {
    pub action_buttons: Vec<(PinActionKind, RectF)>,
    pub toolbar: ToolbarLayout,
}

impl PinOverlayLayout {
    pub fn hit_test_action(&self, pt: PointF) -> Option<PinActionKind> {
        self.action_buttons
            .iter()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
    }

    /// The button under `pt` in either bar; a change means the highlight moved.
    pub fn hover_target(&self, pt: PointF) -> (Option<PinActionKind>, Option<ToolbarButtonKind>) {
        (self.hit_test_action(pt), self.toolbar.hit_test(pt))
    }
}

pub struct PinWindowView<'a> {
    pub viewport_logical: (f32, f32),
    pub image_logical: (f32, f32),
    pub zoom: f32,
    pub scale_factor: f32,
    pub doc: &'a SchimDocument,
    pub filters: &'a ResolvedFilters,
    pub is_editing: bool,
    pub is_hovered: bool,
    /// Cursor position in window coordinates while the cursor is over the Pin.
    pub hover_point: Option<PointF>,
    pub ocr_mode: bool,
    pub ocr_selected_rects: &'a [RectF],
    pub active_tool: ToolKind,
    pub filter_mode: FilterMode,
    pub active_color: ColorRgba,
    pub stroke_width: f32,
    pub hidden_text_node: Option<NodeId>,
    /// Label the button under the cursor (the hover delay has elapsed).
    pub show_tooltip: bool,
    /// Bindings named in tooltips.
    pub shortcuts: &'a ShortcutConfig,
}

/// Where a pin's base layer (`base_w`×`base_h` physical pixels) lands in the pin window, in
/// window physical pixels: scaled by `zoom` from the top-left, clipped to the image viewport.
pub fn pin_base_dest_phys(view: &PinWindowView<'_>, base_w: u32, base_h: u32) -> (RectF, RectF) {
    let zoom = view.zoom.max(0.1);
    let scale = view.scale_factor.max(0.1);
    let full = RectF::new(0.0, 0.0, base_w as f32 * zoom, base_h as f32 * zoom);
    let clip_w = (view.image_logical.0 * scale).min(full.width);
    let clip_h = (view.image_logical.1 * scale).min(full.height);
    let dest = RectF::new(0.0, 0.0, clip_w, clip_h);
    let src = RectF::new(0.0, 0.0, clip_w / zoom, clip_h / zoom);
    (dest, src)
}

/// Renders a floating Pin window with vector-sharp zoom and optional bottom editing toolbar.
pub fn draw_pin_window(
    scene: &mut Scene,
    view: &PinWindowView<'_>,
    text_engine: &mut TextEngine,
) -> PinOverlayLayout {
    scene.reset();
    let (img_w, img_h) = view.image_logical;
    let scale = f64::from(view.scale_factor.max(0.1));
    let zoom = f64::from(view.zoom.max(0.1));
    let ui_to_phys = Affine::scale(scale);
    let crop_logical = view.doc.crop_logical_rect();

    // Clip vector annotations strictly inside the pin's image viewport. The pinned pixels
    // come from the window's GPU base layer, composited underneath (see `pin_base_dest_phys`).
    let img_clip = Rect::new(0.0, 0.0, f64::from(img_w), f64::from(img_h));
    scene.push_clip_layer(Fill::NonZero, ui_to_phys, &img_clip);

    let doc_to_pin_phys = Affine::scale(zoom * scale)
        * Affine::translate((-f64::from(crop_logical.x), -f64::from(crop_logical.y)));

    draw_annotations(
        scene,
        view.doc,
        view.filters,
        text_engine,
        view.scale_factor,
        doc_to_pin_phys,
        view.hidden_text_node,
        view.is_editing && !view.ocr_mode,
    );

    if view.ocr_mode
        && let Some(ocr_doc) = &view.doc.ocr_cache
    {
        draw_ocr_overlay(
            scene,
            ocr_doc,
            view.ocr_selected_rects,
            text_engine,
            doc_to_pin_phys,
            ui_to_phys,
            view.image_logical,
        );
    }
    scene.pop_layer();

    // Crisp outer border
    let border_color = if view.is_editing {
        Color::from_rgba8(59, 130, 246, 235)
    } else if view.is_hovered {
        Color::from_rgba8(56, 189, 248, 190)
    } else {
        Color::from_rgba8(255, 255, 255, 72)
    };
    scene.stroke(&Stroke::new(1.5), ui_to_phys, border_color, None, &img_clip);

    if view.is_editing
        && !view.ocr_mode
        && matches!(view.active_tool, ToolKind::Mosaic | ToolKind::Blur)
        && view.filter_mode == FilterMode::Brush
        && let Some(pt) = view.hover_point
        && RectF::new(0.0, 0.0, img_w, img_h).contains(pt)
    {
        draw_brush_cursor_ring(
            scene,
            pt,
            filter_brush_radius(view.stroke_width) * view.zoom.max(0.1),
            ui_to_phys,
        );
    }

    let mut layout = PinOverlayLayout::default();

    if view.is_hovered && !view.is_editing && !view.ocr_mode {
        layout.action_buttons = draw_pin_action_bar(scene, img_w, view.hover_point, ui_to_phys);
    }

    if view.is_editing {
        let state = ToolbarState::new(
            view.doc,
            view.active_tool,
            view.filter_mode,
            view.active_color,
            view.ocr_mode,
            view.hover_point,
        );
        layout.toolbar = draw_pin_editing_toolbar(
            scene,
            PointF::new(0.0, img_h + 6.0),
            view.viewport_logical.0,
            &state,
            ui_to_phys,
        );
    }

    if view.show_tooltip
        && let Some(hover) = view.hover_point
    {
        let action = layout
            .action_buttons
            .iter()
            .find(|(_, r)| r.contains(hover))
            .map(|&(kind, rect)| (pin_action_tooltip(kind, view.shortcuts), rect));
        let tool = || {
            let button = layout
                .toolbar
                .buttons
                .iter()
                .find(|b| b.rect.contains(hover))?;
            let text = toolbar_tooltip(button.kind, ToolbarSurface::Pin, view.shortcuts)?;
            Some((text, button.rect))
        };
        if let Some((text, anchor)) = action.or_else(tool) {
            draw_tooltip(
                scene,
                text_engine,
                &text,
                anchor,
                view.viewport_logical,
                ui_to_phys,
            );
        }
    }

    layout
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudButtonKind {
    PauseResume,
    Stop,
}

#[derive(Debug, Clone, Default)]
pub struct HudLayout {
    pub buttons: Vec<(HudButtonKind, RectF)>,
}

impl HudLayout {
    pub fn hit_test(&self, pt: PointF) -> Option<HudButtonKind> {
        self.buttons
            .iter()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
    }
}

pub struct RecordingHudView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub elapsed_secs: u64,
    pub format_label: &'a str,
    pub is_paused: bool,
    pub supports_pause: bool,
}

/// Renders the compact floating recording HUD bar (hidden from OS capture via NSWindowSharingType::None).
pub fn draw_recording_hud(
    scene: &mut Scene,
    view: &RecordingHudView<'_>,
    text_engine: &mut TextEngine,
) -> HudLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let ui_to_phys = Affine::scale(f64::from(view.scale_factor.max(0.1)));

    let bg = RoundedRect::new(1.0, 1.0, f64::from(vw - 1.0), f64::from(vh - 1.0), 10.0);
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(24, 24, 27, 240),
        None,
        &bg,
    );
    scene.stroke(
        &Stroke::new(1.2),
        ui_to_phys,
        Color::from_rgba8(255, 255, 255, 48),
        None,
        &bg,
    );

    let dot_color = if view.is_paused {
        Color::from_rgba8(250, 204, 21, 255)
    } else {
        Color::from_rgba8(239, 68, 68, 255)
    };
    let dot = Circle::new((18.0, f64::from(vh * 0.5)), 5.0);
    scene.fill(Fill::NonZero, ui_to_phys, dot_color, None, &dot);

    let mins = view.elapsed_secs / 60;
    let secs = view.elapsed_secs % 60;
    let label = format!("REC {:02}:{:02} · {}", mins, secs, view.format_label);
    text_engine.draw_text(
        scene,
        &label,
        PointF::new(30.0, vh * 0.5 - 8.0),
        12.0,
        ColorRgba::WHITE,
        None,
        ui_to_phys,
    );

    let mut buttons = Vec::new();
    let stop_rect = RectF::new(vw - 66.0, 6.0, 58.0, vh - 12.0);
    let stop_rr = RoundedRect::from_rect(to_kurbo_rect(stop_rect), 6.0);
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(220, 38, 38, 240),
        None,
        &stop_rr,
    );
    let stop_label = i18n::t().hud_stop;
    let (stop_tw, _) = text_engine.measure_text(stop_label, 11.0, None);
    text_engine.draw_text(
        scene,
        stop_label,
        PointF::new(
            stop_rect.x + (stop_rect.width - stop_tw) * 0.5,
            stop_rect.y + 6.0,
        ),
        11.0,
        ColorRgba::WHITE,
        None,
        ui_to_phys,
    );
    buttons.push((HudButtonKind::Stop, stop_rect));

    if view.supports_pause {
        let pause_rect = RectF::new(vw - 120.0, 6.0, 48.0, vh - 12.0);
        let pause_rr = RoundedRect::from_rect(to_kurbo_rect(pause_rect), 6.0);
        scene.fill(
            Fill::NonZero,
            ui_to_phys,
            Color::from_rgba8(63, 63, 70, 235),
            None,
            &pause_rr,
        );
        let plabel = if view.is_paused {
            i18n::t().hud_resume
        } else {
            i18n::t().hud_pause
        };
        let (ptw, _) = text_engine.measure_text(plabel, 11.0, None);
        text_engine.draw_text(
            scene,
            plabel,
            PointF::new(
                pause_rect.x + (pause_rect.width - ptw) * 0.5,
                pause_rect.y + 6.0,
            ),
            11.0,
            ColorRgba::WHITE,
            None,
            ui_to_phys,
        );
        buttons.push((HudButtonKind::PauseResume, pause_rect));
    }

    HudLayout { buttons }
}
