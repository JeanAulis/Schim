//! 2D vector canvas renderer for annotations, selection mask, 11x11 pixel loupe, and floating toolbar.

use schim_core::i18n;
use schim_core::{
    AnnotationNode, ColorFormat, ColorRgba, NodeId, PointF, RectF, RgbaFrame, SchimDocument,
    ToolKind, WindowRectInfo,
};
use vello::kurbo::{Affine, BezPath, Cap, Circle, Ellipse, Join, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};
use vello::Scene;

use crate::filters::{rgba_to_brush, ResolvedFilters};
use crate::overlays::draw_ocr_overlay;
use crate::text::TextEngine;

/// Button identifiers inside the floating secondary-edit toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarButtonKind {
    Tool(ToolKind),
    ColorSwatch(ColorRgba),
    Undo,
    Redo,
    Pin,
    Ocr,
    RecordMp4,
    RecordGif,
    Save,
    Copy,
    Cancel,
}

#[derive(Debug, Clone, Copy)]
pub struct ToolbarButtonRect {
    pub kind: ToolbarButtonKind,
    pub rect: RectF,
}

#[derive(Debug, Clone, Default)]
pub struct ToolbarLayout {
    pub bar_rect: RectF,
    pub buttons: Vec<ToolbarButtonRect>,
}

impl ToolbarLayout {
    pub fn hit_test(&self, pt: PointF) -> Option<ToolbarButtonKind> {
        self.buttons
            .iter()
            .find(|b| b.rect.contains(pt))
            .map(|b| b.kind)
    }

    pub fn contains(&self, pt: PointF) -> bool {
        self.bar_rect.contains(pt)
    }
}

/// View parameters passed by the capture overlay window each frame.
pub struct CaptureOverlayView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub doc: &'a SchimDocument,
    pub base_frame: &'a RgbaFrame,
    pub base_brush: &'a vello::peniko::ImageBrush,
    pub filters: &'a ResolvedFilters,
    pub selection_rect: Option<RectF>,
    pub selection_confirmed: bool,
    pub hovered_window: Option<&'a WindowRectInfo>,
    pub active_tool: ToolKind,
    pub active_color: ColorRgba,
    pub cursor_logical: PointF,
    pub color_format: ColorFormat,
    pub show_loupe: bool,
    pub hidden_text_node: Option<NodeId>,
    pub ocr_mode: bool,
    pub ocr_selected_rects: &'a [RectF],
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

    if draw_selection_handles {
        if let Some(sel_id) = doc.selected_node {
            if let Some(node) = doc.get_node(sel_id) {
                let b = node.bounding_rect().expanded(5.0);
                let box_rect = to_kurbo_rect(b);
                let dashed = Stroke::new(1.5).with_dashes(0.0, [4.0, 4.0]);
                scene.stroke(
                    &dashed,
                    base_transform,
                    Color::from_rgba8(59, 130, 246, 240),
                    None,
                    &box_rect,
                );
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
            let c = Circle::new((f64::from(center.x), f64::from(center.y)), f64::from(*radius));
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
        AnnotationNode::Mosaic {
            region, block_size, ..
        } => {
            if let Some(brush) = filters.mosaics.get(block_size) {
                draw_clipped_filter(scene, region, brush, base_transform, img_to_logical);
            }
        }
        AnnotationNode::Blur { region, sigma, .. } => {
            let tenths = (*sigma * 10.0).round().max(10.0) as u32;
            if let Some(brush) = filters.blurs.get(&tenths) {
                draw_clipped_filter(scene, region, brush, base_transform, img_to_logical);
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
    brush: &vello::peniko::ImageBrush,
    base_transform: Affine,
    img_to_logical: Affine,
) {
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

fn smooth_path(mut iter: impl Iterator<Item = PointF>) -> BezPath {
    let mut path = BezPath::new();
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
    let img_to_phys = Affine::IDENTITY;

    scene.draw_image(view.base_brush, img_to_phys);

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

    if view.ocr_mode {
        if let Some(ocr_doc) = &view.doc.ocr_cache {
            draw_ocr_overlay(
                scene,
                ocr_doc,
                view.ocr_selected_rects,
                text_engine,
                logical_to_phys,
                logical_to_phys,
                view.viewport_logical,
            );
        }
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
            for h in schim_core::annotation::rect_8_handles(RectF::new(clamped_x0, clamped_y0, cw, ch)) {
                let c = Circle::new((f64::from(h.position.x), f64::from(h.position.y)), 4.0);
                scene.fill(Fill::NonZero, logical_to_phys, Color::WHITE, None, &c);
                scene.stroke(&Stroke::new(1.5), logical_to_phys, accent, None, &c);
            }
        }

        let phys_w = (cw * view.scale_factor).round() as u32;
        let phys_h = (ch * view.scale_factor).round() as u32;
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
        let pill_x = (clamped_x0 + 2.0).min((vw - 180.0).max(4.0));
        let (tw, _) = text_engine.measure_text(&size_label, 12.0, None);
        let pill_rect = RoundedRect::new(
            f64::from(pill_x),
            f64::from(pill_y),
            f64::from(pill_x + tw + 16.0),
            f64::from(pill_y + 22.0),
            6.0,
        );
        scene.fill(
            Fill::NonZero,
            logical_to_phys,
            Color::from_rgba8(24, 24, 27, 220),
            None,
            &pill_rect,
        );
        text_engine.draw_text(
            scene,
            &size_label,
            PointF::new(pill_x + 8.0, pill_y + 4.0),
            12.0,
            ColorRgba::WHITE,
            None,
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

    if view.selection_confirmed {
        if let Some(sel) = view.selection_rect {
            return draw_capture_toolbar(scene, view, text_engine, sel.normalized(), logical_to_phys);
        }
    }

    ToolbarLayout::default()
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

    let box_w = 154.0f32;
    let box_h = 166.0f32;
    let mut lx = view.cursor_logical.x + 18.0;
    let mut ly = view.cursor_logical.y + 18.0;
    if lx + box_w > vw - 8.0 {
        lx = view.cursor_logical.x - box_w - 18.0;
    }
    if ly + box_h > vh - 8.0 {
        ly = view.cursor_logical.y - box_h - 18.0;
    }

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

    let cell = 12.0f32;
    let gx = lx + 11.0;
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

    let info_y = gy + 11.0 * cell + 8.0;
    let swatch = RoundedRect::new(
        f64::from(gx),
        f64::from(info_y + 2.0),
        f64::from(gx + 12.0),
        f64::from(info_y + 14.0),
        3.0,
    );
    scene.fill(Fill::NonZero, logical_to_phys, to_peniko(center_color), None, &swatch);
    let formatted = view.color_format.format(center_color);
    text_engine.draw_text(
        scene,
        &formatted,
        PointF::new(gx + 18.0, info_y),
        11.0,
        ColorRgba::WHITE,
        Some(114.0),
        logical_to_phys,
    );
    let hint = i18n::fill(i18n::t().picker_hint, &[&view.color_format.label()]);
    text_engine.draw_text(
        scene,
        &hint,
        PointF::new(gx, info_y + 16.0),
        10.0,
        ColorRgba::rgb(161, 161, 170),
        Some(132.0),
        logical_to_phys,
    );
}

fn draw_capture_toolbar(
    scene: &mut Scene,
    view: &CaptureOverlayView<'_>,
    text_engine: &mut TextEngine,
    sel: RectF,
    logical_to_phys: Affine,
) -> ToolbarLayout {
    let (vw, vh) = view.viewport_logical;
    let items = capture_toolbar_items();
    let items = items.as_slice();
    let colors = [
        ColorRgba::RED,
        ColorRgba::ORANGE,
        ColorRgba::YELLOW,
        ColorRgba::GREEN,
        ColorRgba::BLUE,
        ColorRgba::WHITE,
    ];
    let total_w = estimate_toolbar_width(items, &colors);
    let bar_h = 38.0f32;
    let bx = if sel.x > 8.0 && sel.x + total_w <= vw - 8.0 {
        sel.x.max(8.0)
    } else {
        (sel.right() - total_w)
            .max(8.0)
            .min((vw - total_w - 8.0).max(8.0))
    };
    let by = if sel.bottom() + 10.0 + bar_h <= vh - 6.0 {
        sel.bottom() + 10.0
    } else if sel.y - 10.0 - bar_h >= 6.0 {
        sel.y - 10.0 - bar_h
    } else {
        (vh - bar_h - 12.0).max(8.0)
    };

    draw_toolbar_rows(
        scene,
        text_engine,
        items,
        &colors,
        PointF::new(bx, by),
        (vw - 16.0).max(total_w),
        view.active_tool,
        view.active_color,
        view.ocr_mode,
        logical_to_phys,
    )
}

/// Shared multi-row-capable toolbar drawer used by both CaptureOverlay and PinWindow editing mode.
#[allow(clippy::too_many_arguments)]
pub fn draw_pin_editing_toolbar(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    origin: PointF,
    max_width: f32,
    active_tool: ToolKind,
    active_color: ColorRgba,
    ocr_mode: bool,
    logical_to_phys: Affine,
) -> ToolbarLayout {
    let items = pin_toolbar_items();
    let items = items.as_slice();
    let colors = [
        ColorRgba::RED,
        ColorRgba::ORANGE,
        ColorRgba::YELLOW,
        ColorRgba::GREEN,
        ColorRgba::BLUE,
        ColorRgba::WHITE,
    ];
    draw_toolbar_rows(
        scene,
        text_engine,
        items,
        &colors,
        origin,
        max_width.max(220.0),
        active_tool,
        active_color,
        ocr_mode,
        logical_to_phys,
    )
}

pub fn estimate_pin_toolbar_height(max_width: f32) -> f32 {
    let widths = pin_toolbar_items()
        .into_iter()
        .map(|(_, _, w)| w)
        .chain([18.0; 6]);
    let mut rows = 1usize;
    let mut x = 8.0f32;
    for w in widths {
        if x + w + 4.0 > max_width.max(220.0) - 8.0 && x > 8.0 {
            rows += 1;
            x = 8.0;
        }
        x += w + 4.0;
    }
    (rows as f32) * 32.0 + 10.0
}

/// Rough advance width of `text` at `font_size`, without shaping. Wide (CJK / symbol)
/// glyphs count as one em, everything else ~0.58 em. Used where layout must be known
/// before a `TextEngine` is available, so drawing and estimation always agree.
pub(crate) fn approx_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|c| if c >= '\u{1100}' { font_size } else { font_size * 0.58 })
        .sum()
}

/// Button width for a 12pt toolbar label; never narrower than the hand-tuned CJK width.
fn toolbar_button_width(label: &str, min: f32) -> f32 {
    min.max(approx_text_width(label, 12.0) + 14.0)
}

fn sized(items: &[(ToolbarButtonKind, &'static str, f32)]) -> Vec<(ToolbarButtonKind, &'static str, f32)> {
    items
        .iter()
        .map(|&(kind, label, min)| (kind, label, toolbar_button_width(label, min)))
        .collect()
}

fn annotation_tool_items(t: &'static i18n::Strings) -> [(ToolbarButtonKind, &'static str, f32); 12] {
    [
        (ToolbarButtonKind::Tool(ToolKind::Select), t.tool_select, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Rect), t.tool_rect, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Ellipse), t.tool_ellipse, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Arrow), t.tool_arrow, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Pen), t.tool_pen, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Highlighter), t.tool_highlighter, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::StepCounter), t.tool_step, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Mosaic), t.tool_mosaic, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Blur), t.tool_blur, 26.0),
        (ToolbarButtonKind::Tool(ToolKind::Text), t.tool_text, 26.0),
        (ToolbarButtonKind::Undo, t.tool_undo, 26.0),
        (ToolbarButtonKind::Redo, t.tool_redo, 26.0),
    ]
}

/// Capture overlay toolbar, in the active UI language.
fn capture_toolbar_items() -> Vec<(ToolbarButtonKind, &'static str, f32)> {
    let t = i18n::t();
    let mut items = annotation_tool_items(t).to_vec();
    items.extend([
        (ToolbarButtonKind::Pin, t.tool_pin, 38.0),
        (ToolbarButtonKind::Ocr, t.tool_ocr, 38.0),
        (ToolbarButtonKind::RecordMp4, t.tool_record, 38.0),
        (ToolbarButtonKind::RecordGif, "GIF", 32.0),
        (ToolbarButtonKind::Save, t.tool_save, 26.0),
        (ToolbarButtonKind::Copy, t.tool_copy, 42.0),
        (ToolbarButtonKind::Cancel, "✕", 26.0),
    ]);
    sized(&items)
}

/// Pin editing toolbar, in the active UI language. Shared by drawing and height estimation.
fn pin_toolbar_items() -> Vec<(ToolbarButtonKind, &'static str, f32)> {
    let t = i18n::t();
    let mut items = annotation_tool_items(t).to_vec();
    items.extend([
        (ToolbarButtonKind::Ocr, t.tool_ocr, 36.0),
        (ToolbarButtonKind::Save, t.tool_save, 26.0),
        (ToolbarButtonKind::Copy, t.tool_copy, 40.0),
        (ToolbarButtonKind::Cancel, t.tool_done, 38.0),
    ]);
    sized(&items)
}

fn estimate_toolbar_width(items: &[(ToolbarButtonKind, &str, f32)], colors: &[ColorRgba]) -> f32 {
    let mut w = 16.0f32;
    for (_, _, bw) in items {
        w += *bw + 4.0;
    }
    w += (colors.len() as f32) * 21.0 + 4.0;
    w
}

#[allow(clippy::too_many_arguments)]
fn draw_toolbar_rows(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    items: &[(ToolbarButtonKind, &str, f32)],
    colors: &[ColorRgba],
    origin: PointF,
    max_width: f32,
    active_tool: ToolKind,
    active_color: ColorRgba,
    ocr_mode: bool,
    logical_to_phys: Affine,
) -> ToolbarLayout {
    let mut placed: Vec<(ToolbarButtonKind, Option<&str>, RectF)> = Vec::new();
    let pad_x = 8.0f32;
    let pad_y = 5.0f32;
    let row_h = 28.0f32;
    let row_step = 32.0f32;
    let gap = 4.0f32;

    let mut cx = origin.x + pad_x;
    let mut cy = origin.y + pad_y;
    let mut max_right = origin.x + 120.0;

    for (idx, (kind, label, bw)) in items.iter().enumerate() {
        if cx + *bw > origin.x + max_width - pad_x && cx > origin.x + pad_x {
            cx = origin.x + pad_x;
            cy += row_step;
        }
        let rect = RectF::new(cx, cy, *bw, row_h);
        placed.push((*kind, Some(*label), rect));
        max_right = max_right.max(rect.right() + pad_x);
        cx += *bw + gap;

        if idx == 9 {
            for &c in colors {
                let cw = 18.0f32;
                if cx + cw > origin.x + max_width - pad_x && cx > origin.x + pad_x {
                    cx = origin.x + pad_x;
                    cy += row_step;
                }
                let cr = RectF::new(cx, cy + 5.0, cw, cw);
                placed.push((ToolbarButtonKind::ColorSwatch(c), None, cr));
                max_right = max_right.max(cr.right() + pad_x);
                cx += cw + 3.0;
            }
            cx += 3.0;
        }
    }

    let bar_rect = RectF::new(
        origin.x,
        origin.y,
        (max_right - origin.x).min(max_width),
        (cy - origin.y) + row_h + pad_y,
    );
    let bar_rr = RoundedRect::from_rect(to_kurbo_rect(bar_rect), 10.0);
    scene.fill(
        Fill::NonZero,
        logical_to_phys,
        Color::from_rgba8(24, 24, 27, 238),
        None,
        &bar_rr,
    );
    scene.stroke(
        &Stroke::new(1.0),
        logical_to_phys,
        Color::from_rgba8(255, 255, 255, 42),
        None,
        &bar_rr,
    );

    let mut buttons = Vec::with_capacity(placed.len());
    for (kind, label_opt, r) in placed {
        match kind {
            ToolbarButtonKind::ColorSwatch(c) => {
                let center = r.center();
                let dot = Circle::new((f64::from(center.x), f64::from(center.y)), 6.5);
                scene.fill(Fill::NonZero, logical_to_phys, to_peniko(c), None, &dot);
                if c == active_color {
                    scene.stroke(
                        &Stroke::new(2.0),
                        logical_to_phys,
                        Color::WHITE,
                        None,
                        &Circle::new((f64::from(center.x), f64::from(center.y)), 8.2),
                    );
                }
            }
            _ => {
                let label = label_opt.unwrap_or("");
                let is_active = matches!(kind, ToolbarButtonKind::Tool(t) if t == active_tool)
                    || (kind == ToolbarButtonKind::Ocr && ocr_mode);
                let is_primary = kind == ToolbarButtonKind::Copy;
                if is_active || is_primary {
                    let bg_c = if is_primary {
                        Color::from_rgba8(34, 197, 94, 230)
                    } else {
                        Color::from_rgba8(59, 130, 246, 230)
                    };
                    let btn_rr = RoundedRect::from_rect(to_kurbo_rect(r), 6.0);
                    scene.fill(Fill::NonZero, logical_to_phys, bg_c, None, &btn_rr);
                }
                let (tw, _) = text_engine.measure_text(label, 12.0, None);
                text_engine.draw_text(
                    scene,
                    label,
                    PointF::new(r.x + (r.width - tw) * 0.5, r.y + 7.0),
                    12.0,
                    ColorRgba::WHITE,
                    None,
                    logical_to_phys,
                );
            }
        }
        buttons.push(ToolbarButtonRect { kind, rect: r });
    }

    ToolbarLayout { bar_rect, buttons }
}

pub fn frame_to_image_brush(frame: &RgbaFrame) -> vello::peniko::ImageBrush {
    rgba_to_brush(frame.data.clone(), frame.width, frame.height)
}

/// Shares the capture buffer with the scene for the lifetime of the overlay.
pub fn shared_frame_to_image_brush(frame: std::sync::Arc<RgbaFrame>) -> vello::peniko::ImageBrush {
    let (width, height) = (frame.width, frame.height);
    crate::filters::blob_to_brush(vello::peniko::Blob::new(frame), width, height)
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
