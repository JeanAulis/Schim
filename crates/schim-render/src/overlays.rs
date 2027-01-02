//! Renderers for Live-Text OCR overlay, vector-sharp Pin windows, and Recording HUD.

use schim_core::i18n;
mod hud;
pub use hud::*;
use schim_core::{
    ColorRgba, FilterMode, NodeId, OcrDocument, PointF, RectF, SchimDocument, ShortcutConfig,
    ToolKind,
};
use vello::Scene;
use vello::kurbo::{Affine, Rect, Stroke};
use vello::peniko::{Color, Fill};

use crate::canvas::{
    active_brush_preview_radius, draw_annotations, draw_brush_cursor_ring, to_kurbo_rect,
};
use crate::filters::ResolvedFilters;
use crate::text::TextEngine;
use crate::toolbar::{
    ToolbarButtonKind, ToolbarLayout, ToolbarState, draw_pin_action_bar, draw_pin_editing_toolbar,
};
use crate::tooltip::{ToolbarSurface, draw_tooltip, pin_action_tooltip, toolbar_tooltip};

/// Draw the recognized lines in document space. Place the live hint separately
/// in window coordinates, after masking and toolbar layout.
pub fn draw_ocr_overlay(
    scene: &mut Scene,
    ocr_doc: &OcrDocument,
    selected_rects: &[RectF],
    doc_to_phys: Affine,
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
}

pub(crate) fn live_hint(ocr_doc: &OcrDocument) -> &'static str {
    if ocr_doc.is_empty() {
        i18n::t().ocr_hint_empty
    } else {
        i18n::t().ocr_hint_live
    }
}

pub fn draw_ocr_hint(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    tr: Affine,
    viewport: (f32, f32),
    hint: &str,
    dark: bool,
    avoid: &[RectF],
) {
    let pal = crate::theme::Palette::resolve(dark);
    let max_width = (viewport.0 - 32.).max(1.);
    let label = text_engine.build_layout(hint, 11., pal.text_primary, Some(max_width));
    let width = label.width().ceil() + 16.;
    let height = label.height().ceil() + 10.;
    if height > viewport.1 - 12. || width > viewport.0 - 12. {
        return;
    }
    let x = viewport.0 - width - 6.;
    let mut y = 6.;
    for _ in 0..=avoid.len() {
        let next = avoid.iter().find(|r| {
            r.width > 0. && r.right() + 6. > x && r.bottom() + 6. > y && r.y - 6. < y + height
        });
        let Some(r) = next else {
            break;
        };
        y = r.bottom() + 6.;
    }
    if y + height > viewport.1 - 6. {
        return;
    }
    crate::toolbar::panel(scene, RectF::new(x, y, width, height), pal, tr);
    TextEngine::paint(scene, &label, PointF::new(x + 8., y + 5.), tr);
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
    action_bar: RectF,
    pub action_buttons: Vec<(PinActionKind, RectF)>,
    pub toolbar: ToolbarLayout,
}

impl PinOverlayLayout {
    pub fn over_actions(&self, pt: PointF) -> bool {
        !self.action_buttons.is_empty() && self.action_bar.contains(pt)
    }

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
    pub toolbar_controls: crate::toolbar::ToolbarControls,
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
        draw_ocr_overlay(scene, ocr_doc, view.ocr_selected_rects, doc_to_pin_phys);
        draw_ocr_hint(
            scene,
            text_engine,
            ui_to_phys,
            view.image_logical,
            live_hint(ocr_doc),
            view.toolbar_controls.dark,
            &[],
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
        && let Some(radius) =
            active_brush_preview_radius(view.active_tool, view.filter_mode, view.stroke_width)
        && let Some(pt) = view.hover_point
        && RectF::new(0.0, 0.0, img_w, img_h).contains(pt)
    {
        draw_brush_cursor_ring(scene, pt, radius * view.zoom.max(0.1), ui_to_phys);
    }

    let mut layout = PinOverlayLayout::default();

    if view.is_hovered && !view.is_editing && !view.ocr_mode {
        (layout.action_bar, layout.action_buttons) = draw_pin_action_bar(
            scene,
            (
                img_w.min(view.viewport_logical.0),
                img_h.min(view.viewport_logical.1),
            ),
            view.hover_point,
            view.toolbar_controls.dark,
            ui_to_phys,
        );
    }

    if view.is_editing {
        let mut state = ToolbarState::new(
            view.doc,
            view.active_tool,
            view.filter_mode,
            view.active_color,
            view.stroke_width,
            view.ocr_mode,
            view.hover_point,
        );
        state.controls = view.toolbar_controls;
        layout.toolbar = draw_pin_editing_toolbar(
            scene,
            PointF::new(0.0, img_h + 6.0),
            view.viewport_logical.0,
            &state,
            text_engine,
            ui_to_phys,
        );
    }

    let hover = view.hover_point.filter(|_| view.show_tooltip);
    let action = hover
        .and_then(|pt| layout.action_buttons.iter().find(|(_, r)| r.contains(pt)))
        .map(|&(kind, rect)| (pin_action_tooltip(kind, view.shortcuts), rect));
    let tool = || {
        let button = layout
            .toolbar
            .tooltip_target(view.toolbar_controls.focus, hover)?;
        let text = toolbar_tooltip(button.kind, ToolbarSurface::Pin, view.shortcuts)?;
        Some((text, layout.toolbar.tooltip_anchor(button.rect)))
    };
    if let Some((text, anchor)) = action.or_else(tool) {
        draw_tooltip(
            scene,
            text_engine,
            &text,
            anchor,
            view.viewport_logical,
            view.toolbar_controls.dark,
            ui_to_phys,
        );
    }

    layout
}
