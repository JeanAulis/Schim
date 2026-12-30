//! 2D vector canvas renderer for annotations, selection mask, and 11x11 pixel loupe.

use schim_core::{
    AnnotationNode, ColorFormat, ColorRgba, FilterMode, NodeId, PointF, RectF, RgbaFrame,
    STROKE_WIDTH_MAX, STROKE_WIDTH_MIN, SchimDocument, ShortcutConfig, ToolKind, WindowRectInfo,
    filter_brush_radius, format_stroke_width,
};
use vello::Scene;
use vello::kurbo::{Affine, BezPath, Cap, Circle, Ellipse, Join, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

use crate::filters::{FilterImage, ResolvedFilters};
use crate::overlays::draw_ocr_overlay;
use crate::text::TextEngine;
use crate::toolbar::{ToolbarLayout, ToolbarState, draw_capture_toolbar};
use crate::tooltip::{ToolbarSurface, draw_tooltip, toolbar_tooltip};

/// View parameters passed by the capture overlay window each frame.
pub struct CaptureOverlayView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub doc: &'a SchimDocument,
    /// CPU copy of the screenshot, sampled only by the colour-picker loupe. The pixels on
    /// screen come from the window's GPU base layer, composited under this scene.
    pub base_frame: &'a RgbaFrame,
    pub filters: &'a ResolvedFilters,
    pub selection_rect: Option<RectF>,
    pub selection_confirmed: bool,
    pub hovered_window: Option<&'a WindowRectInfo>,
    pub active_tool: ToolKind,
    pub filter_mode: FilterMode,
    pub active_color: ColorRgba,
    pub stroke_width: f32,
    pub cursor_logical: PointF,
    pub color_format: ColorFormat,
    pub show_loupe: bool,
    pub hidden_text_node: Option<NodeId>,
    pub ocr_mode: bool,
    pub ocr_selected_rects: &'a [RectF],
    /// Label the toolbar button under the cursor (the hover delay has elapsed).
    pub show_tooltip: bool,
    pub toolbar_controls: crate::toolbar::ToolbarControls,
    /// Briefly show a floating thickness pill next to the cursor after adjusting width.
    pub show_stroke_hud: bool,
    /// Bindings named in toolbar tooltips.
    pub shortcuts: &'a ShortcutConfig,
}

/// Renders all vector and filter annotations of `doc` into `scene` under `base_transform`.
pub fn draw_annotations(
    scene: &mut Scene,
    doc: &SchimDocument,
    filters: &ResolvedFilters,
    text_engine: &mut TextEngine,
    scale_factor: f32,
    base_transform: Affine,
    hidden_text_node: Option<NodeId>,
    draw_selection_handles: bool,
) {
    let img_to_logical = base_transform * Affine::scale(1.0 / f64::from(scale_factor.max(0.1)));

    for b in &doc.translation {
        let clip = to_kurbo_rect(b.rect);
        let card = RoundedRect::from_rect(
            clip.inflate(1.5 / scale_factor as f64, 1.5 / scale_factor as f64),
            if b.bg.a < 255 { 3. } else { 0. },
        );
        scene.fill(Fill::NonZero, base_transform, to_peniko(b.bg), None, &card);
        scene.push_clip_layer(Fill::NonZero, base_transform, &clip);
        text_engine.draw_translation(scene, b, base_transform);
        scene.pop_layer();
    }
    for node in &doc.annotations {
        if hidden_text_node == Some(node.id()) {
            continue;
        }
        draw_single_node(
            scene,
            node,
            filters,
            text_engine,
            base_transform,
            img_to_logical,
        );
    }

    if draw_selection_handles
        && let Some(sel_id) = doc.selected_node
        && let Some(node) = doc.get_node(sel_id)
    {
        for h in node.control_handles() {
            let c = Circle::new((f64::from(h.position.x), f64::from(h.position.y)), 5.0);
            scene.fill(Fill::NonZero, base_transform, Color::WHITE, None, &c);
            scene.stroke(
                &Stroke::new(1.8),
                base_transform,
                Color::from_rgba8(37, 99, 235, 255),
                None,
                &c,
            );
        }
    }
}

fn draw_single_node(
    scene: &mut Scene,
    node: &AnnotationNode,
    filters: &ResolvedFilters,
    text_engine: &mut TextEngine,
    base_transform: Affine,
    img_to_logical: Affine,
) {
    match node {
        AnnotationNode::Rect {
            bounds,
            style,
            radius,
            ..
        } => {
            let r = bounds.normalized();
            let shape = RoundedRect::from_rect(to_kurbo_rect(r), f64::from(*radius));
            if let Some(fill) = style.fill_color {
                scene.fill(Fill::NonZero, base_transform, to_peniko(fill), None, &shape);
            }
            scene.stroke(
                &Stroke::new(f64::from(style.stroke_width)),
                base_transform,
                to_peniko(style.stroke_color),
                None,
                &shape,
            );
        }
        AnnotationNode::Ellipse { bounds, style, .. } => {
            let r = bounds.normalized();
            let c = r.center();
            let ell = Ellipse::new(
                (f64::from(c.x), f64::from(c.y)),
                (f64::from(r.width * 0.5), f64::from(r.height * 0.5)),
                0.0,
            );
            if let Some(fill) = style.fill_color {
                scene.fill(Fill::NonZero, base_transform, to_peniko(fill), None, &ell);
            }
            scene.stroke(
                &Stroke::new(f64::from(style.stroke_width)),
                base_transform,
                to_peniko(style.stroke_color),
                None,
                &ell,
            );
        }
        AnnotationNode::Arrow {
            start,
            end,
            ctrl,
            style,
            ..
        } => {
            draw_arrow(
                scene,
                *start,
                *end,
                *ctrl,
                style.color,
                style.stroke_width,
                style.head_size,
                base_transform,
            );
        }
        AnnotationNode::Pen {
            points,
            width,
            color,
            ..
        } => {
            if points.is_empty() {
                return;
            }
            if points.len() == 1 {
                let p = points[0];
                let dot = Circle::new((f64::from(p.x), f64::from(p.y)), f64::from(*width * 0.5));
                scene.fill(Fill::NonZero, base_transform, to_peniko(*color), None, &dot);
                return;
            }
            let path = smooth_path(points.iter().map(|p| p.point()));
            let stroke = Stroke::new(f64::from(*width))
                .with_caps(Cap::Round)
                .with_join(Join::Round);
            scene.stroke(&stroke, base_transform, to_peniko(*color), None, &path);
        }
        AnnotationNode::Highlighter {
            points,
            width,
            color,
            ..
        } => {
            if points.is_empty() {
                return;
            }
            let path = smooth_path(points.iter().copied());
            let stroke = Stroke::new(f64::from(*width))
                .with_caps(Cap::Round)
                .with_join(Join::Round);
            scene.stroke(
                &stroke,
                base_transform,
                to_peniko(color.with_alpha(96)),
                None,
                &path,
            );
        }
        AnnotationNode::StepCounter {
            center,
            index,
            radius,
            color,
            ..
        } => {
            let c = Circle::new(
                (f64::from(center.x), f64::from(center.y)),
                f64::from(*radius),
            );
            scene.fill(Fill::NonZero, base_transform, to_peniko(*color), None, &c);
            scene.stroke(&Stroke::new(2.0), base_transform, Color::WHITE, None, &c);
            let label = index.to_string();
            let font_size = (*radius * 1.15).clamp(11.0, 26.0);
            let (tw, th) = text_engine.measure_text(&label, font_size, None);
            let origin = PointF::new(center.x - tw * 0.5, center.y - th * 0.55);
            text_engine.draw_text(
                scene,
                &label,
                origin,
                font_size,
                ColorRgba::WHITE,
                None,
                base_transform,
            );
        }
        AnnotationNode::Mosaic { id, region, .. } | AnnotationNode::Blur { id, region, .. } => {
            if let Some(image) = filters.nodes.get(id) {
                draw_clipped_filter(scene, region, image, base_transform, img_to_logical);
            }
        }
        AnnotationNode::Text {
            origin,
            content,
            font,
            box_width,
            ..
        } => {
            text_engine.draw_text(
                scene,
                content,
                *origin,
                font.font_size,
                font.color,
                *box_width,
                base_transform,
            );
        }
    }
}

fn draw_clipped_filter(
    scene: &mut Scene,
    region: &schim_core::FilterRegion,
    image: &FilterImage,
    base_transform: Affine,
    img_to_logical: Affine,
) {
    let brush = &image.brush;
    let img_to_logical = img_to_logical
        * Affine::translate((
            f64::from(image.origin_phys.0),
            f64::from(image.origin_phys.1),
        ));
    match region {
        schim_core::FilterRegion::Rect(r) => {
            let nr = r.normalized();
            if nr.width < 1.0 || nr.height < 1.0 {
                return;
            }
            let clip = to_kurbo_rect(nr);
            scene.push_clip_layer(Fill::NonZero, base_transform, &clip);
            scene.draw_image(brush, img_to_logical);
            scene.pop_layer();
        }
        schim_core::FilterRegion::Brush { points, radius } => {
            if points.is_empty() {
                return;
            }
            if points.len() == 1 {
                let c = Circle::new(
                    (f64::from(points[0].x), f64::from(points[0].y)),
                    f64::from(*radius),
                );
                scene.push_clip_layer(Fill::NonZero, base_transform, &c);
                scene.draw_image(brush, img_to_logical);
                scene.pop_layer();
                return;
            }
            let path = smooth_path(points.iter().copied());
            let stroke = Stroke::new(f64::from(*radius * 2.0))
                .with_caps(Cap::Round)
                .with_join(Join::Round);
            scene.push_clip_layer(&stroke, base_transform, &path);
            scene.draw_image(brush, img_to_logical);
            scene.pop_layer();
        }
    }
}

fn draw_arrow(
    scene: &mut Scene,
    start: PointF,
    end: PointF,
    ctrl: Option<PointF>,
    color: ColorRgba,
    stroke_width: f32,
    head_size: f32,
    transform: Affine,
) {
    let tangent_from = ctrl.unwrap_or(start);
    let dx = end.x - tangent_from.x;
    let dy = end.y - tangent_from.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 2.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head = head_size.min(len * 0.55).max(8.0);
    let shaft_end = PointF::new(end.x - ux * (head * 0.65), end.y - uy * (head * 0.65));

    let mut shaft = BezPath::new();
    shaft.move_to((f64::from(start.x), f64::from(start.y)));
    if let Some(c) = ctrl {
        shaft.quad_to(
            (f64::from(c.x), f64::from(c.y)),
            (f64::from(shaft_end.x), f64::from(shaft_end.y)),
        );
    } else {
        shaft.line_to((f64::from(shaft_end.x), f64::from(shaft_end.y)));
    }
    let stroke = Stroke::new(f64::from(stroke_width))
        .with_caps(Cap::Round)
        .with_join(Join::Round);
    scene.stroke(&stroke, transform, to_peniko(color), None, &shaft);

    let px = -uy;
    let py = ux;
    let base_cx = end.x - ux * head;
    let base_cy = end.y - uy * head;
    let half_w = head * 0.48;

    let mut tri = BezPath::new();
    tri.move_to((f64::from(end.x), f64::from(end.y)));
    tri.line_to((
        f64::from(base_cx + px * half_w),
        f64::from(base_cy + py * half_w),
    ));
    tri.line_to((
        f64::from(base_cx - px * half_w),
        f64::from(base_cy - py * half_w),
    ));
    tri.close_path();
    scene.fill(Fill::NonZero, transform, to_peniko(color), None, &tri);
}

fn smooth_path(mut iter: impl ExactSizeIterator<Item = PointF>) -> BezPath {
    let mut path = BezPath::with_capacity(iter.len() + 1);
    let Some(first) = iter.next() else {
        return path;
    };
    path.move_to((f64::from(first.x), f64::from(first.y)));
    let mut prev = first;
    for pt in iter {
        let mid_x = (prev.x + pt.x) * 0.5;
        let mid_y = (prev.y + pt.y) * 0.5;
        path.quad_to(
            (f64::from(prev.x), f64::from(prev.y)),
            (f64::from(mid_x), f64::from(mid_y)),
        );
        prev = pt;
    }
    path.line_to((f64::from(prev.x), f64::from(prev.y)));
    path
}

/// Renders the full capture overlay (frozen desktop, dark mask, window snap, annotations, OCR, loupe, toolbar).
pub fn draw_capture_overlay(
    scene: &mut Scene,
    view: &CaptureOverlayView<'_>,
    text_engine: &mut TextEngine,
) -> ToolbarLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let scale = f64::from(view.scale_factor.max(0.1));
    let logical_to_phys = Affine::scale(scale);

    // The screenshot itself is not part of the scene: the window composites its GPU base
    // layer underneath, keeping full-screen pixels out of vello's image atlas.
    draw_annotations(
        scene,
        view.doc,
        view.filters,
        text_engine,
        view.scale_factor,
        logical_to_phys,
        view.hidden_text_node,
        view.selection_confirmed && !view.ocr_mode,
    );

    if view.ocr_mode
        && let Some(ocr_doc) = &view.doc.ocr_cache
    {
        draw_ocr_overlay(scene, ocr_doc, view.ocr_selected_rects, logical_to_phys);
    }

    let mask_color = Color::from_rgba8(0, 0, 0, 120);
    let active_rect = view.selection_rect.map(|r| r.normalized()).or_else(|| {
        view.hovered_window.map(|w| {
            RectF::new(
                w.logical_rect.x as f32,
                w.logical_rect.y as f32,
                w.logical_rect.width as f32,
                w.logical_rect.height as f32,
            )
        })
    });

    let mut dimension_badge = RectF::default();
    if let Some(sel) = active_rect {
        let clamped_x0 = sel.x.clamp(0.0, vw);
        let clamped_y0 = sel.y.clamp(0.0, vh);
        let clamped_x1 = sel.right().clamp(0.0, vw);
        let clamped_y1 = sel.bottom().clamp(0.0, vh);
        let cw = (clamped_x1 - clamped_x0).max(0.0);
        let ch = (clamped_y1 - clamped_y0).max(0.0);

        let masks = [
            Rect::new(0.0, 0.0, f64::from(vw), f64::from(clamped_y0)),
            Rect::new(0.0, f64::from(clamped_y1), f64::from(vw), f64::from(vh)),
            Rect::new(
                0.0,
                f64::from(clamped_y0),
                f64::from(clamped_x0),
                f64::from(clamped_y1),
            ),
            Rect::new(
                f64::from(clamped_x1),
                f64::from(clamped_y0),
                f64::from(vw),
                f64::from(clamped_y1),
            ),
        ];
        for m in masks {
            if m.width() > 0.0 && m.height() > 0.0 {
                scene.fill(Fill::NonZero, logical_to_phys, mask_color, None, &m);
            }
        }

        let border_rect = Rect::new(
            f64::from(clamped_x0),
            f64::from(clamped_y0),
            f64::from(clamped_x1),
            f64::from(clamped_y1),
        );
        let accent = Color::from_rgba8(56, 189, 248, 255);
        scene.stroke(
            &Stroke::new(if view.selection_rect.is_some() {
                1.8
            } else {
                2.5
            }),
            logical_to_phys,
            accent,
            None,
            &border_rect,
        );

        if view.selection_rect.is_some() {
            for h in
                schim_core::annotation::rect_8_handles(RectF::new(clamped_x0, clamped_y0, cw, ch))
            {
                let c = Circle::new((f64::from(h.position.x), f64::from(h.position.y)), 4.0);
                scene.fill(Fill::NonZero, logical_to_phys, Color::WHITE, None, &c);
                scene.stroke(&Stroke::new(1.5), logical_to_phys, accent, None, &c);
            }
        }

        let (phys_w, phys_h) = if view.selection_confirmed {
            (view.doc.crop_rect.width, view.doc.crop_rect.height)
        } else {
            (
                (cw * view.scale_factor).round() as u32,
                (ch * view.scale_factor).round() as u32,
            )
        };
        let size_label = if let (None, Some(win)) = (view.selection_rect, view.hovered_window) {
            if win.owner_name.is_empty() {
                format!("{} × {}", phys_w, phys_h)
            } else {
                format!("{} · {} × {}", win.owner_name, phys_w, phys_h)
            }
        } else {
            format!("{} × {}", phys_w, phys_h)
        };
        let pill_y = if clamped_y0 > 30.0 {
            clamped_y0 - 28.0
        } else {
            clamped_y0 + 8.0
        };
        let label = text_engine.build_layout(&size_label, 12., ColorRgba::WHITE, None);
        let width = label.full_width().ceil() + 16.;
        let pill_x = (clamped_x0 + 2.).min((vw - width - 4.).max(4.));
        dimension_badge = RectF::new(pill_x, pill_y, width, 22.);
        let pill_rect = RoundedRect::from_rect(to_kurbo_rect(dimension_badge), 6.);
        scene.fill(
            Fill::NonZero,
            logical_to_phys,
            Color::from_rgba8(24, 24, 27, 220),
            None,
            &pill_rect,
        );
        TextEngine::paint(
            scene,
            &label,
            PointF::new(pill_x + 8., pill_y + 11. - label.height() / 2.),
            logical_to_phys,
        );
    } else {
        let full = Rect::new(0.0, 0.0, f64::from(vw), f64::from(vh));
        scene.fill(
            Fill::NonZero,
            logical_to_phys,
            Color::from_rgba8(0, 0, 0, 64),
            None,
            &full,
        );
    }

    if view.show_loupe {
        draw_loupe(scene, view, text_engine, logical_to_phys);
    }

    if view.selection_confirmed
        && let Some(sel) = view.selection_rect
    {
        let mut state = ToolbarState::new(
            view.doc,
            view.active_tool,
            view.filter_mode,
            view.active_color,
            view.stroke_width,
            view.ocr_mode,
            Some(view.cursor_logical),
        );
        state.controls = view.toolbar_controls;
        let layout = draw_capture_toolbar(
            scene,
            (vw, vh),
            sel.normalized(),
            &state,
            text_engine,
            logical_to_phys,
        );
        if view.ocr_mode
            && let Some(ocr_doc) = &view.doc.ocr_cache
        {
            crate::overlays::draw_ocr_hint(
                scene,
                text_engine,
                logical_to_phys,
                (vw, vh),
                crate::overlays::live_hint(ocr_doc),
                view.toolbar_controls.dark,
                &[dimension_badge, layout.bar_rect],
            );
        }
        if !view.ocr_mode
            && !layout.contains(view.cursor_logical)
            && let Some(radius) =
                active_brush_preview_radius(view.active_tool, view.filter_mode, view.stroke_width)
        {
            draw_brush_cursor_ring(scene, view.cursor_logical, radius, logical_to_phys);
        }
        if view.show_stroke_hud
            && !view.ocr_mode
            && view.active_tool.supports_stroke_width(view.filter_mode)
        {
            draw_stroke_hud_pill(
                scene,
                text_engine,
                view.cursor_logical,
                (vw, vh),
                view.active_tool,
                view.active_color,
                view.stroke_width,
                logical_to_phys,
            );
        }
        if let Some(button) = layout.tooltip_target(
            view.toolbar_controls.focus,
            view.show_tooltip.then_some(view.cursor_logical),
        ) && let Some(text) =
            toolbar_tooltip(button.kind, ToolbarSurface::Capture, view.shortcuts)
        {
            draw_tooltip(
                scene,
                text_engine,
                &text,
                layout.tooltip_anchor(button.rect),
                (vw, vh),
                view.toolbar_controls.dark,
                logical_to_phys,
            );
        }
        return layout;
    }

    ToolbarLayout::default()
}

pub(crate) fn active_brush_preview_radius(
    tool: ToolKind,
    filter_mode: FilterMode,
    stroke_width: f32,
) -> Option<f32> {
    match tool {
        ToolKind::Mosaic | ToolKind::Blur if filter_mode == FilterMode::Brush => {
            Some(filter_brush_radius(stroke_width))
        }
        ToolKind::Pen => Some((stroke_width * 0.5).max(2.0)),
        ToolKind::Highlighter => Some(((stroke_width * 5.0).max(16.0)) * 0.5),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_stroke_hud_pill(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    cursor: PointF,
    viewport: (f32, f32),
    active_tool: ToolKind,
    active_color: ColorRgba,
    stroke_width: f32,
    transform: Affine,
) {
    let label = format!("{} px", format_stroke_width(stroke_width));
    let (tw, th) = text_engine.measure_text(&label, 11.0, None);
    let pill_w = 24.0 + tw + 10.0;
    let pill_h = 22.0f32;
    let (vw, vh) = viewport;
    let x = (cursor.x + 16.0).min((vw - pill_w - 8.0).max(8.0)).max(8.0);
    let y = if cursor.y - pill_h - 14.0 >= 8.0 {
        cursor.y - pill_h - 14.0
    } else {
        (cursor.y + 18.0).min((vh - pill_h - 8.0).max(8.0))
    };
    let pill = RoundedRect::new(
        f64::from(x),
        f64::from(y),
        f64::from(x + pill_w),
        f64::from(y + pill_h),
        6.0,
    );
    scene.fill(
        Fill::NonZero,
        transform,
        Color::from_rgba8(24, 24, 27, 232),
        None,
        &pill,
    );
    scene.stroke(
        &Stroke::new(1.0),
        transform,
        Color::from_rgba8(255, 255, 255, 48),
        None,
        &pill,
    );
    let ratio =
        ((stroke_width - STROKE_WIDTH_MIN) / (STROKE_WIDTH_MAX - STROKE_WIDTH_MIN)).clamp(0.0, 1.0);
    let dot_r = 2.0 + 4.5 * ratio.sqrt();
    let dot_color = if matches!(active_tool, ToolKind::Mosaic | ToolKind::Blur) {
        Color::from_rgba8(255, 255, 255, 235)
    } else {
        to_peniko(active_color)
    };
    scene.fill(
        Fill::NonZero,
        transform,
        dot_color,
        None,
        &Circle::new(
            (f64::from(x + 12.0), f64::from(y + pill_h * 0.5)),
            f64::from(dot_r),
        ),
    );
    text_engine.draw_text(
        scene,
        &label,
        PointF::new(x + 22.0, y + (pill_h - th) * 0.5),
        11.0,
        ColorRgba::WHITE,
        None,
        transform,
    );
}

pub(crate) fn draw_brush_cursor_ring(
    scene: &mut Scene,
    center: PointF,
    radius: f32,
    transform: Affine,
) {
    let c = Circle::new(
        (f64::from(center.x), f64::from(center.y)),
        f64::from(radius),
    );
    scene.stroke(
        &Stroke::new(2.0),
        transform,
        Color::from_rgba8(0, 0, 0, 145),
        None,
        &c,
    );
    scene.stroke(
        &Stroke::new(1.1),
        transform,
        Color::from_rgba8(255, 255, 255, 220),
        None,
        &c,
    );
}

fn draw_loupe(
    scene: &mut Scene,
    view: &CaptureOverlayView<'_>,
    text_engine: &mut TextEngine,
    logical_to_phys: Affine,
) {
    let (vw, vh) = view.viewport_logical;
    let phys_x = (view.cursor_logical.x * view.scale_factor).round() as i32;
    let phys_y = (view.cursor_logical.y * view.scale_factor).round() as i32;
    let patch = view.base_frame.sample_patch(phys_x, phys_y, 5);
    let center_color = patch[11 * 5 + 5];

    // Keep the sampled grid at its original scale. Only the two label rows
    // need extra space for a long format or a customized copy shortcut.
    let formatted = view.color_format.format(center_color);
    let value = text_engine.build_layout(&formatted, 11., ColorRgba::WHITE, None);
    // A selection handle can show both the magnifier and the toolbar. Color
    // copy only works before confirmation. Leave the toolbar label cached
    // while resizing instead of replacing it twice on every pointer move.
    let hint = (!view.selection_confirmed)
        .then(|| text_engine.picker_hint(view.shortcuts.local_copy_color, view.color_format));
    let cell = 12.0f32;
    let grid = 11. * cell;
    let info_top = 10. + grid + 8.;
    let value_h = value.height().ceil().max(16.);
    let min_inner = if view.color_format == ColorFormat::Oklch {
        160.
    } else {
        grid
    };
    let box_w = min_inner
        .max(value.full_width() + 18.)
        .max(hint.map_or(0., |h| h.full_width()))
        .ceil()
        + 22.;
    let box_h = info_top + value_h + hint.map_or(0., |h| h.height().ceil()) + 8.;
    let lx = loupe_axis(view.cursor_logical.x, box_w, vw);
    let ly = loupe_axis(view.cursor_logical.y, box_h, vh);

    let bg = RoundedRect::new(
        f64::from(lx),
        f64::from(ly),
        f64::from(lx + box_w),
        f64::from(ly + box_h),
        10.0,
    );
    scene.fill(
        Fill::NonZero,
        logical_to_phys,
        Color::from_rgba8(20, 20, 24, 235),
        None,
        &bg,
    );
    scene.stroke(
        &Stroke::new(1.0),
        logical_to_phys,
        Color::from_rgba8(255, 255, 255, 48),
        None,
        &bg,
    );

    let gx = lx + ((box_w - grid) * 0.5).floor();
    let gy = ly + 10.0;
    for row in 0..11 {
        for col in 0..11 {
            let c = patch[row * 11 + col];
            let r = Rect::new(
                f64::from(gx + (col as f32) * cell),
                f64::from(gy + (row as f32) * cell),
                f64::from(gx + ((col + 1) as f32) * cell),
                f64::from(gy + ((row + 1) as f32) * cell),
            );
            scene.fill(Fill::NonZero, logical_to_phys, to_peniko(c), None, &r);
        }
    }
    let center_rect = Rect::new(
        f64::from(gx + 5.0 * cell),
        f64::from(gy + 5.0 * cell),
        f64::from(gx + 6.0 * cell),
        f64::from(gy + 6.0 * cell),
    );
    scene.stroke(
        &Stroke::new(1.5),
        logical_to_phys,
        Color::from_rgba8(56, 189, 248, 255),
        None,
        &center_rect,
    );

    let info_x = lx + 11.;
    let info_y = ly + info_top;
    let swatch = RoundedRect::new(
        f64::from(info_x),
        f64::from(info_y + 2.0),
        f64::from(info_x + 12.0),
        f64::from(info_y + 14.0),
        3.0,
    );
    scene.fill(
        Fill::NonZero,
        logical_to_phys,
        to_peniko(center_color),
        None,
        &swatch,
    );
    TextEngine::paint(
        scene,
        &value,
        PointF::new(info_x + 18., info_y),
        logical_to_phys,
    );
    if let Some(hint) = hint {
        TextEngine::paint(
            scene,
            hint,
            PointF::new(info_x, info_y + value_h),
            logical_to_phys,
        );
    }
}

fn loupe_axis(pointer: f32, size: f32, limit: f32) -> f32 {
    let end = (limit - size - 8.).max(8.);
    let start = if pointer + 18. <= end {
        pointer + 18.
    } else {
        pointer - size - 18.
    };
    start.clamp(8., end)
}

#[test]
fn loupe_keeps_its_text_and_sample_inside_the_viewport() {
    for size in [154., 182., 193., 244.] {
        for limit in [320., 480., 680., 1024.] {
            for pointer in [0., 8., limit / 2., limit - size - 18., limit - 1.] {
                let offset = loupe_axis(pointer, size, limit);
                assert!(offset >= 8. && offset + size <= limit - 8.);
                if limit >= size * 2. + 52. {
                    assert!(offset >= pointer + 18. || offset + size <= pointer - 18.);
                }
            }
        }
    }
}

pub(crate) fn to_kurbo_rect(r: RectF) -> Rect {
    let nr = r.normalized();
    Rect::new(
        f64::from(nr.x),
        f64::from(nr.y),
        f64::from(nr.right()),
        f64::from(nr.bottom()),
    )
}

pub(crate) fn to_peniko(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}
