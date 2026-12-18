//! Non-destructive vector annotation primitives, hit testing, and handle dragging.

use serde::{Deserialize, Serialize};

use crate::color::ColorRgba;
use crate::geometry::{PointF, RectF};

pub type NodeId = u64;

/// Active drawing/editing tool selected by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ToolKind {
    #[default]
    Select,
    Rect,
    Ellipse,
    Arrow,
    Pen,
    Highlighter,
    StepCounter,
    Mosaic,
    Blur,
    Text,
}

impl ToolKind {
    /// Whether this tool has an adjustable stroke/brush thickness in `filter_mode`.
    /// `Select` has no thickness concept, and `Mosaic`/`Blur` in `FilterMode::Rect`
    /// draw a marquee box rather than a brush stroke.
    pub const fn supports_stroke_width(self, filter_mode: FilterMode) -> bool {
        match self {
            Self::Select => false,
            Self::Mosaic | Self::Blur => matches!(filter_mode, FilterMode::Brush),
            Self::Rect
            | Self::Ellipse
            | Self::Arrow
            | Self::Pen
            | Self::Highlighter
            | Self::StepCounter
            | Self::Text => true,
        }
    }
}

pub const STROKE_WIDTH_MIN: f32 = 1.0;
pub const STROKE_WIDTH_MAX: f32 = 24.0;
/// Ordered thickness stops (logical px) used by wheel and +/- stepping.
/// Includes Settings presets (1.5, 3.0, 5.0, 8.0) with finer stops for thin lines.
pub const STROKE_WIDTH_STEPS: &[f32] = &[
    1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0,
    22.0, 24.0,
];

/// Clamps an annotation stroke width into `[STROKE_WIDTH_MIN, STROKE_WIDTH_MAX]`.
pub fn clamp_stroke_width(width: f32) -> f32 {
    if !width.is_finite() {
        3.0
    } else {
        width.clamp(STROKE_WIDTH_MIN, STROKE_WIDTH_MAX)
    }
}

/// Steps `current` along `STROKE_WIDTH_STEPS` by `steps` notches (`> 0` thicker, `< 0` thinner),
/// clamped to `[STROKE_WIDTH_MIN, STROKE_WIDTH_MAX]`.
pub fn step_stroke_width(current: f32, steps: i32) -> f32 {
    const EPS: f32 = 1e-3;
    let clamped = clamp_stroke_width(current);
    if steps == 0 {
        return clamped;
    }
    let last_idx = STROKE_WIDTH_STEPS.len() - 1;
    let mut val = clamped;
    if steps > 0 {
        for _ in 0..steps {
            match STROKE_WIDTH_STEPS.iter().position(|&s| s > val + EPS) {
                Some(idx) => val = STROKE_WIDTH_STEPS[idx],
                None => {
                    val = STROKE_WIDTH_STEPS[last_idx];
                    break;
                }
            }
        }
    } else {
        for _ in 0..steps.unsigned_abs() {
            match STROKE_WIDTH_STEPS.iter().rposition(|&s| s < val - EPS) {
                Some(idx) => val = STROKE_WIDTH_STEPS[idx],
                None => {
                    val = STROKE_WIDTH_STEPS[0];
                    break;
                }
            }
        }
    }
    val
}

/// Compact display string for a stroke width (e.g. `"1.5"`, `"3"`, `"12"`).
pub fn format_stroke_width(width: f32) -> String {
    let w = clamp_stroke_width(width);
    if (w.fract()).abs() < 0.05 {
        format!("{}", w.round() as u32)
    } else {
        format!("{w:.1}")
    }
}

/// Per-tool thickness state within an editing session.
/// Each thickness-capable tool starts at `default_width` and retains its own
/// adjustments independently across tool switches.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolStrokeWidths {
    default_width: f32,
    rect: f32,
    ellipse: f32,
    arrow: f32,
    pen: f32,
    highlighter: f32,
    step_counter: f32,
    mosaic: f32,
    blur: f32,
    text: f32,
}

impl ToolStrokeWidths {
    pub fn new(default_width: f32) -> Self {
        let w = clamp_stroke_width(default_width);
        Self {
            default_width: w,
            rect: w,
            ellipse: w,
            arrow: w,
            pen: w,
            highlighter: w,
            step_counter: w,
            mosaic: w,
            blur: w,
            text: w,
        }
    }

    pub fn width_for(&self, tool: ToolKind) -> f32 {
        match tool {
            ToolKind::Select => self.default_width,
            ToolKind::Rect => self.rect,
            ToolKind::Ellipse => self.ellipse,
            ToolKind::Arrow => self.arrow,
            ToolKind::Pen => self.pen,
            ToolKind::Highlighter => self.highlighter,
            ToolKind::StepCounter => self.step_counter,
            ToolKind::Mosaic => self.mosaic,
            ToolKind::Blur => self.blur,
            ToolKind::Text => self.text,
        }
    }

    fn slot_mut(&mut self, tool: ToolKind) -> Option<&mut f32> {
        match tool {
            ToolKind::Select => None,
            ToolKind::Rect => Some(&mut self.rect),
            ToolKind::Ellipse => Some(&mut self.ellipse),
            ToolKind::Arrow => Some(&mut self.arrow),
            ToolKind::Pen => Some(&mut self.pen),
            ToolKind::Highlighter => Some(&mut self.highlighter),
            ToolKind::StepCounter => Some(&mut self.step_counter),
            ToolKind::Mosaic => Some(&mut self.mosaic),
            ToolKind::Blur => Some(&mut self.blur),
            ToolKind::Text => Some(&mut self.text),
        }
    }

    /// Sets the stroke width for `tool` if it supports thickness in `filter_mode`.
    /// Returns `Some(new_width)` when the value actually changed.
    pub fn set_for(&mut self, tool: ToolKind, filter_mode: FilterMode, width: f32) -> Option<f32> {
        if !tool.supports_stroke_width(filter_mode) {
            return None;
        }
        let next = clamp_stroke_width(width);
        let slot = self.slot_mut(tool)?;
        if (*slot - next).abs() < 1e-3 {
            return None;
        }
        *slot = next;
        Some(next)
    }

    /// Steps the stroke width for `tool` by `steps` notches if supported in `filter_mode`.
    /// Returns `Some(new_width)` when the value actually changed.
    pub fn step_for(&mut self, tool: ToolKind, filter_mode: FilterMode, steps: i32) -> Option<f32> {
        if steps == 0 || !tool.supports_stroke_width(filter_mode) {
            return None;
        }
        let current = self.width_for(tool);
        let next = step_stroke_width(current, steps);
        self.set_for(tool, filter_mode, next)
    }

    pub fn can_decrease(&self, tool: ToolKind, filter_mode: FilterMode) -> bool {
        tool.supports_stroke_width(filter_mode) && self.width_for(tool) > STROKE_WIDTH_MIN + 1e-3
    }

    pub fn can_increase(&self, tool: ToolKind, filter_mode: FilterMode) -> bool {
        tool.supports_stroke_width(filter_mode) && self.width_for(tool) < STROKE_WIDTH_MAX - 1e-3
    }
}

/// Converts discrete mouse-wheel line deltas and smooth trackpad pixel deltas into
/// integer step counts without over-scrolling on high-resolution trackpads.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WheelStepAccumulator {
    pixel_accum: f32,
}

impl WheelStepAccumulator {
    /// Logical scroll pixels required per discrete thickness step on smooth trackpads.
    pub const PIXEL_STEP_THRESHOLD: f32 = 18.0;
    /// Maximum steps emitted from a single wheel event to prevent instant jumps.
    pub const MAX_STEPS_PER_EVENT: i32 = 4;

    pub fn reset(&mut self) {
        self.pixel_accum = 0.0;
    }

    /// Processes a discrete mouse-wheel line delta (`y > 0` increases thickness).
    pub fn push_line_delta(&mut self, delta_y: f32) -> i32 {
        self.pixel_accum = 0.0;
        if !delta_y.is_finite() || delta_y.abs() < 0.01 {
            return 0;
        }
        let mag = (delta_y.abs().round() as i32).clamp(1, Self::MAX_STEPS_PER_EVENT);
        if delta_y > 0.0 { mag } else { -mag }
    }

    /// Processes a smooth trackpad pixel delta in physical pixels (`scale_factor` normalizes DPI).
    pub fn push_pixel_delta(&mut self, phys_delta_y: f64, scale_factor: f32) -> i32 {
        if !phys_delta_y.is_finite() || phys_delta_y.abs() < 0.01 {
            return 0;
        }
        let logical_y = (phys_delta_y as f32) / scale_factor.max(0.1);
        if self.pixel_accum * logical_y < 0.0 {
            self.pixel_accum = 0.0;
        }
        self.pixel_accum += logical_y;
        let raw = (self.pixel_accum / Self::PIXEL_STEP_THRESHOLD).trunc() as i32;
        if raw != 0 {
            self.pixel_accum -= raw as f32 * Self::PIXEL_STEP_THRESHOLD;
        }
        raw.clamp(-Self::MAX_STEPS_PER_EVENT, Self::MAX_STEPS_PER_EVENT)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokeFillStyle {
    pub stroke_color: ColorRgba,
    pub stroke_width: f32,
    pub fill_color: Option<ColorRgba>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArrowStyle {
    pub color: ColorRgba,
    pub stroke_width: f32,
    pub head_size: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokePoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
}

impl StrokePoint {
    pub const fn new(x: f32, y: f32, pressure: f32) -> Self {
        Self { x, y, pressure }
    }

    pub const fn point(self) -> PointF {
        PointF::new(self.x, self.y)
    }
}

/// How `Mosaic` and `Blur` regions are drawn: freehand brush stroke or rectangle marquee.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FilterMode {
    #[default]
    Brush,
    Rect,
}

/// Brush radius in logical pixels derived from the active stroke width.
pub fn filter_brush_radius(stroke_width: f32) -> f32 {
    (stroke_width * 3.5 + 4.0).clamp(8.0, 48.0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FilterRegion {
    Rect(RectF),
    Brush { points: Vec<PointF>, radius: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub font_size: f32,
    pub color: ColorRgba,
    pub bold: bool,
    pub italic: bool,
    pub font_family: Option<String>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: 18.0,
            color: ColorRgba::RED,
            bold: false,
            italic: false,
            font_family: None,
        }
    }
}

/// Interactive handle role used when editing a selected node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlHandleKind {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Start,
    End,
    ControlPoint,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlHandle {
    pub kind: ControlHandleKind,
    pub position: PointF,
}

/// Vector and filter annotations stored in base-frame logical coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnnotationNode {
    Rect {
        id: NodeId,
        bounds: RectF,
        style: StrokeFillStyle,
        radius: f32,
    },
    Ellipse {
        id: NodeId,
        bounds: RectF,
        style: StrokeFillStyle,
    },
    Arrow {
        id: NodeId,
        start: PointF,
        end: PointF,
        ctrl: Option<PointF>,
        style: ArrowStyle,
    },
    Pen {
        id: NodeId,
        points: Vec<StrokePoint>,
        width: f32,
        color: ColorRgba,
    },
    Highlighter {
        id: NodeId,
        points: Vec<PointF>,
        width: f32,
        color: ColorRgba,
    },
    StepCounter {
        id: NodeId,
        center: PointF,
        index: u32,
        radius: f32,
        color: ColorRgba,
    },
    Mosaic {
        id: NodeId,
        region: FilterRegion,
        block_size: u32,
    },
    Blur {
        id: NodeId,
        region: FilterRegion,
        sigma: f32,
    },
    Text {
        id: NodeId,
        origin: PointF,
        content: String,
        font: TextStyle,
        box_width: Option<f32>,
    },
}

impl AnnotationNode {
    pub fn id(&self) -> NodeId {
        match self {
            Self::Rect { id, .. }
            | Self::Ellipse { id, .. }
            | Self::Arrow { id, .. }
            | Self::Pen { id, .. }
            | Self::Highlighter { id, .. }
            | Self::StepCounter { id, .. }
            | Self::Mosaic { id, .. }
            | Self::Blur { id, .. }
            | Self::Text { id, .. } => *id,
        }
    }

    pub fn set_id(&mut self, new_id: NodeId) {
        match self {
            Self::Rect { id, .. }
            | Self::Ellipse { id, .. }
            | Self::Arrow { id, .. }
            | Self::Pen { id, .. }
            | Self::Highlighter { id, .. }
            | Self::StepCounter { id, .. }
            | Self::Mosaic { id, .. }
            | Self::Blur { id, .. }
            | Self::Text { id, .. } => *id = new_id,
        }
    }

    pub fn bounding_rect(&self) -> RectF {
        match self {
            Self::Rect { bounds, .. } | Self::Ellipse { bounds, .. } => bounds.normalized(),
            Self::Arrow {
                start, end, ctrl, ..
            } => {
                let mut r = RectF::from_points(*start, *end);
                if let Some(c) = ctrl {
                    r = r.union(RectF::new(c.x, c.y, 0.0, 0.0));
                }
                r
            }
            Self::Pen { points, width, .. } => {
                points_bounds(points.iter().map(|p| p.point())).expanded(*width * 0.5)
            }
            Self::Highlighter { points, width, .. } => {
                points_bounds(points.iter().copied()).expanded(*width * 0.5)
            }
            Self::StepCounter { center, radius, .. } => RectF::new(
                center.x - radius,
                center.y - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            Self::Mosaic { region, .. } | Self::Blur { region, .. } => match region {
                FilterRegion::Rect(r) => r.normalized(),
                FilterRegion::Brush { points, radius } => {
                    points_bounds(points.iter().copied()).expanded(*radius)
                }
            },
            Self::Text {
                origin,
                content,
                font,
                box_width,
                ..
            } => {
                let lines = content.split('\n').collect::<Vec<_>>();
                let max_chars = lines
                    .iter()
                    .map(|l| l.chars().count())
                    .max()
                    .unwrap_or(1)
                    .max(1);
                let est_w = box_width
                    .unwrap_or((max_chars as f32) * font.font_size * 0.65)
                    .max(32.0);
                let est_h = (lines.len().max(1) as f32) * font.font_size * 1.3;
                RectF::new(origin.x, origin.y, est_w, est_h)
            }
        }
    }

    pub fn hit_test_node(&self, pt: PointF, tolerance: f32) -> bool {
        let tol = tolerance.max(4.0);
        match self {
            Self::Rect { bounds, style, .. } => {
                let r = bounds.normalized();
                if style.fill_color.is_some() {
                    return r.expanded(tol).contains(pt);
                }
                let outer = r.expanded(tol + style.stroke_width * 0.5);
                let inner = r.expanded(-(tol + style.stroke_width * 0.5));
                outer.contains(pt) && !inner.contains(pt)
            }
            Self::Ellipse { bounds, style, .. } => {
                let r = bounds.normalized();
                let rx = (r.width * 0.5).max(1.0);
                let ry = (r.height * 0.5).max(1.0);
                let c = r.center();
                let dx = (pt.x - c.x) / rx;
                let dy = (pt.y - c.y) / ry;
                let norm = (dx * dx + dy * dy).sqrt();
                if style.fill_color.is_some() {
                    norm <= 1.0 + tol / rx.min(ry)
                } else {
                    let edge_tol = (tol + style.stroke_width * 0.5) / rx.min(ry);
                    (norm - 1.0).abs() <= edge_tol
                }
            }
            Self::Arrow {
                start,
                end,
                ctrl,
                style,
                ..
            } => {
                let threshold = tol + style.stroke_width * 0.5;
                match ctrl {
                    None => point_to_segment_dist(pt, *start, *end) <= threshold,
                    Some(c) => {
                        let mut min_d = f32::MAX;
                        let steps = 16;
                        let mut prev = *start;
                        for i in 1..=steps {
                            let t = i as f32 / steps as f32;
                            let inv = 1.0 - t;
                            let cur = PointF::new(
                                inv * inv * start.x + 2.0 * inv * t * c.x + t * t * end.x,
                                inv * inv * start.y + 2.0 * inv * t * c.y + t * t * end.y,
                            );
                            min_d = min_d.min(point_to_segment_dist(pt, prev, cur));
                            prev = cur;
                        }
                        min_d <= threshold
                    }
                }
            }
            Self::Pen { points, width, .. } => {
                polyline_hit_test(points.iter().map(|p| p.point()), pt, tol + *width * 0.5)
            }
            Self::Highlighter { points, width, .. } => {
                polyline_hit_test(points.iter().copied(), pt, tol + *width * 0.5)
            }
            Self::StepCounter { center, radius, .. } => pt.distance_to(*center) <= *radius + tol,
            Self::Mosaic { region, .. } | Self::Blur { region, .. } => match region {
                FilterRegion::Rect(r) => r.normalized().expanded(tol).contains(pt),
                FilterRegion::Brush { points, radius } => {
                    polyline_hit_test(points.iter().copied(), pt, *radius + tol)
                }
            },
            Self::Text { .. } => self.bounding_rect().expanded(tol).contains(pt),
        }
    }

    pub fn control_handles(&self) -> Vec<ControlHandle> {
        match self {
            Self::Rect { bounds, .. }
            | Self::Ellipse { bounds, .. }
            | Self::Mosaic {
                region: FilterRegion::Rect(bounds),
                ..
            }
            | Self::Blur {
                region: FilterRegion::Rect(bounds),
                ..
            } => rect_8_handles(bounds.normalized()),
            Self::Arrow {
                start, end, ctrl, ..
            } => {
                let mid = ctrl.unwrap_or_else(|| {
                    PointF::new((start.x + end.x) * 0.5, (start.y + end.y) * 0.5)
                });
                vec![
                    ControlHandle {
                        kind: ControlHandleKind::Start,
                        position: *start,
                    },
                    ControlHandle {
                        kind: ControlHandleKind::ControlPoint,
                        position: mid,
                    },
                    ControlHandle {
                        kind: ControlHandleKind::End,
                        position: *end,
                    },
                ]
            }
            Self::StepCounter { center, .. } => vec![ControlHandle {
                kind: ControlHandleKind::Move,
                position: *center,
            }],
            Self::Text { .. } => {
                let r = self.bounding_rect();
                vec![
                    ControlHandle {
                        kind: ControlHandleKind::Move,
                        position: r.center(),
                    },
                    ControlHandle {
                        kind: ControlHandleKind::Right,
                        position: PointF::new(r.right(), r.center().y),
                    },
                ]
            }
            Self::Pen { .. }
            | Self::Highlighter { .. }
            | Self::Mosaic {
                region: FilterRegion::Brush { .. },
                ..
            }
            | Self::Blur {
                region: FilterRegion::Brush { .. },
                ..
            } => vec![ControlHandle {
                kind: ControlHandleKind::Move,
                position: self.bounding_rect().center(),
            }],
        }
    }

    pub fn hit_test_handle(&self, pt: PointF, tolerance: f32) -> Option<ControlHandleKind> {
        let tol = tolerance.max(6.0);
        self.control_handles()
            .into_iter()
            .find(|h| h.position.distance_to(pt) <= tol)
            .map(|h| h.kind)
    }

    pub fn apply_handle_drag(&mut self, kind: ControlHandleKind, new_pt: PointF) {
        let current_bounds = self.bounding_rect();
        match self {
            Self::Rect { bounds, .. }
            | Self::Ellipse { bounds, .. }
            | Self::Mosaic {
                region: FilterRegion::Rect(bounds),
                ..
            }
            | Self::Blur {
                region: FilterRegion::Rect(bounds),
                ..
            } => {
                *bounds = drag_rect_handle(bounds.normalized(), kind, new_pt);
            }
            Self::Arrow {
                start, end, ctrl, ..
            } => match kind {
                ControlHandleKind::Start => *start = new_pt,
                ControlHandleKind::End => *end = new_pt,
                ControlHandleKind::ControlPoint => *ctrl = Some(new_pt),
                _ => {}
            },
            Self::StepCounter { center, .. } if kind == ControlHandleKind::Move => {
                *center = new_pt;
            }
            Self::Text {
                origin, box_width, ..
            } => match kind {
                ControlHandleKind::Right => {
                    *box_width = Some((new_pt.x - origin.x).max(40.0));
                }
                ControlHandleKind::Move => {
                    let dx = new_pt.x - current_bounds.center().x;
                    let dy = new_pt.y - current_bounds.center().y;
                    *origin = origin.offset(dx, dy);
                }
                _ => {}
            },
            Self::Mosaic {
                region: FilterRegion::Brush { points, .. },
                ..
            }
            | Self::Blur {
                region: FilterRegion::Brush { points, .. },
                ..
            } if kind == ControlHandleKind::Move => {
                let dx = new_pt.x - current_bounds.center().x;
                let dy = new_pt.y - current_bounds.center().y;
                for p in points {
                    *p = p.offset(dx, dy);
                }
            }
            _ => {}
        }
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Self::Rect { bounds, .. } | Self::Ellipse { bounds, .. } => {
                *bounds = bounds.translate(dx, dy);
            }
            Self::Arrow {
                start, end, ctrl, ..
            } => {
                *start = start.offset(dx, dy);
                *end = end.offset(dx, dy);
                if let Some(c) = ctrl {
                    *c = c.offset(dx, dy);
                }
            }
            Self::Pen { points, .. } => {
                for p in points {
                    p.x += dx;
                    p.y += dy;
                }
            }
            Self::Highlighter { points, .. } => {
                for p in points {
                    *p = p.offset(dx, dy);
                }
            }
            Self::StepCounter { center, .. } => {
                *center = center.offset(dx, dy);
            }
            Self::Mosaic { region, .. } | Self::Blur { region, .. } => match region {
                FilterRegion::Rect(r) => *r = r.translate(dx, dy),
                FilterRegion::Brush { points, .. } => {
                    for p in points {
                        *p = p.offset(dx, dy);
                    }
                }
            },
            Self::Text { origin, .. } => {
                *origin = origin.offset(dx, dy);
            }
        }
    }

    pub fn set_color(&mut self, new_color: ColorRgba) {
        match self {
            Self::Rect { style, .. } | Self::Ellipse { style, .. } => {
                style.stroke_color = new_color;
                if style.fill_color.is_some() {
                    style.fill_color = Some(new_color.with_alpha(64));
                }
            }
            Self::Arrow { style, .. } => style.color = new_color,
            Self::Pen { color, .. } | Self::StepCounter { color, .. } => *color = new_color,
            Self::Highlighter { color, .. } => *color = new_color.with_alpha(96),
            Self::Text { font, .. } => font.color = new_color,
            Self::Mosaic { .. } | Self::Blur { .. } => {}
        }
    }

    /// Creates a new interactive vector/filter node anchored at `anchor` for pointer dragging.
    pub fn new_interactive(
        tool: ToolKind,
        anchor: PointF,
        color: ColorRgba,
        stroke_width: f32,
        filter_mode: FilterMode,
    ) -> Self {
        let filter_region = || match filter_mode {
            FilterMode::Brush => FilterRegion::Brush {
                points: vec![anchor],
                radius: filter_brush_radius(stroke_width),
            },
            FilterMode::Rect => FilterRegion::Rect(RectF::new(anchor.x, anchor.y, 0.0, 0.0)),
        };
        match tool {
            ToolKind::Rect => Self::Rect {
                id: 0,
                bounds: RectF::new(anchor.x, anchor.y, 0.0, 0.0),
                style: StrokeFillStyle {
                    stroke_color: color,
                    stroke_width,
                    fill_color: None,
                },
                radius: 4.0,
            },
            ToolKind::Ellipse => Self::Ellipse {
                id: 0,
                bounds: RectF::new(anchor.x, anchor.y, 0.0, 0.0),
                style: StrokeFillStyle {
                    stroke_color: color,
                    stroke_width,
                    fill_color: None,
                },
            },
            ToolKind::Arrow => Self::Arrow {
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
            ToolKind::Pen => Self::Pen {
                id: 0,
                points: vec![StrokePoint::new(anchor.x, anchor.y, 1.0)],
                width: stroke_width,
                color,
            },
            ToolKind::Highlighter => Self::Highlighter {
                id: 0,
                points: vec![anchor],
                width: (stroke_width * 5.0).max(16.0),
                color: color.with_alpha(96),
            },
            ToolKind::Mosaic => Self::Mosaic {
                id: 0,
                region: filter_region(),
                block_size: 10,
            },
            ToolKind::Blur => Self::Blur {
                id: 0,
                region: filter_region(),
                sigma: 8.0,
            },
            ToolKind::StepCounter => Self::StepCounter {
                id: 0,
                center: anchor,
                index: 0,
                radius: (stroke_width * 3.0 + 6.0).clamp(11.0, 24.0),
                color,
            },
            ToolKind::Text => Self::Text {
                id: 0,
                origin: anchor,
                content: String::new(),
                font: TextStyle {
                    font_size: (stroke_width * 4.0 + 8.0).clamp(14.0, 48.0),
                    color,
                    ..Default::default()
                },
                box_width: None,
            },
            ToolKind::Select => Self::Rect {
                id: 0,
                bounds: RectF::new(anchor.x, anchor.y, 0.0, 0.0),
                style: StrokeFillStyle {
                    stroke_color: color,
                    stroke_width,
                    fill_color: None,
                },
                radius: 4.0,
            },
        }
    }

    /// Updates a node currently being drawn with the pointer from `anchor` to `pt`.
    pub fn update_interactive_drag(&mut self, anchor: PointF, pt: PointF) {
        match self {
            Self::Rect { bounds, .. }
            | Self::Ellipse { bounds, .. }
            | Self::Mosaic {
                region: FilterRegion::Rect(bounds),
                ..
            }
            | Self::Blur {
                region: FilterRegion::Rect(bounds),
                ..
            } => {
                *bounds = RectF::from_points(anchor, pt);
            }
            Self::Arrow { end, .. } => {
                *end = pt;
            }
            Self::Pen { points, .. } => {
                if points
                    .last()
                    .map(|last| last.point().distance_to(pt) >= 1.5)
                    .unwrap_or(true)
                {
                    points.push(StrokePoint::new(pt.x, pt.y, 1.0));
                }
            }
            Self::Highlighter { points, .. }
            | Self::Mosaic {
                region: FilterRegion::Brush { points, .. },
                ..
            }
            | Self::Blur {
                region: FilterRegion::Brush { points, .. },
                ..
            } if points
                .last()
                .map(|last| last.distance_to(pt) >= 2.0)
                .unwrap_or(true) =>
            {
                points.push(pt);
            }
            _ => {}
        }
    }

    pub fn set_stroke_width(&mut self, new_width: f32) {
        let w = new_width.clamp(1.0, 48.0);
        match self {
            Self::Rect { style, .. } | Self::Ellipse { style, .. } => style.stroke_width = w,
            Self::Arrow { style, .. } => {
                style.stroke_width = w;
                style.head_size = (w * 3.5).max(10.0);
            }
            Self::Pen { width, .. } => *width = w,
            Self::Highlighter { width, .. } => *width = (w * 4.0).max(12.0),
            Self::StepCounter { radius, .. } => *radius = (w * 3.0 + 6.0).clamp(10.0, 28.0),
            Self::Mosaic {
                region, block_size, ..
            } => {
                *block_size = (w as u32 * 3).clamp(4, 32);
                if let FilterRegion::Brush { radius, .. } = region {
                    *radius = filter_brush_radius(w);
                }
            }
            Self::Blur { region, sigma, .. } => {
                *sigma = (w * 2.5).clamp(2.0, 24.0);
                if let FilterRegion::Brush { radius, .. } = region {
                    *radius = filter_brush_radius(w);
                }
            }
            Self::Text { font, .. } => font.font_size = (w * 4.0 + 8.0).clamp(12.0, 72.0),
        }
    }
}

pub fn rect_8_handles(r: RectF) -> Vec<ControlHandle> {
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    vec![
        ControlHandle {
            kind: ControlHandleKind::TopLeft,
            position: PointF::new(r.x, r.y),
        },
        ControlHandle {
            kind: ControlHandleKind::Top,
            position: PointF::new(cx, r.y),
        },
        ControlHandle {
            kind: ControlHandleKind::TopRight,
            position: PointF::new(r.right(), r.y),
        },
        ControlHandle {
            kind: ControlHandleKind::Right,
            position: PointF::new(r.right(), cy),
        },
        ControlHandle {
            kind: ControlHandleKind::BottomRight,
            position: PointF::new(r.right(), r.bottom()),
        },
        ControlHandle {
            kind: ControlHandleKind::Bottom,
            position: PointF::new(cx, r.bottom()),
        },
        ControlHandle {
            kind: ControlHandleKind::BottomLeft,
            position: PointF::new(r.x, r.bottom()),
        },
        ControlHandle {
            kind: ControlHandleKind::Left,
            position: PointF::new(r.x, cy),
        },
    ]
}

/// Which resize handle of `r` the point `pt` grabs: a corner within `corner_tol`, otherwise
/// anywhere along an edge within `edge_tol` (inside or outside the rect).
pub fn hit_test_rect_resize(
    r: RectF,
    pt: PointF,
    edge_tol: f32,
    corner_tol: f32,
) -> Option<ControlHandleKind> {
    let r = r.normalized();
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let near = |a: f32, b: f32, tol: f32| (a - b).abs() <= tol;

    for (cx, cy, kind) in [
        (x0, y0, ControlHandleKind::TopLeft),
        (x1, y0, ControlHandleKind::TopRight),
        (x1, y1, ControlHandleKind::BottomRight),
        (x0, y1, ControlHandleKind::BottomLeft),
    ] {
        if near(pt.x, cx, corner_tol) && near(pt.y, cy, corner_tol) {
            return Some(kind);
        }
    }

    let within_x = pt.x >= x0 - edge_tol && pt.x <= x1 + edge_tol;
    let within_y = pt.y >= y0 - edge_tol && pt.y <= y1 + edge_tol;
    if within_x && near(pt.y, y0, edge_tol) {
        Some(ControlHandleKind::Top)
    } else if within_x && near(pt.y, y1, edge_tol) {
        Some(ControlHandleKind::Bottom)
    } else if within_y && near(pt.x, x0, edge_tol) {
        Some(ControlHandleKind::Left)
    } else if within_y && near(pt.x, x1, edge_tol) {
        Some(ControlHandleKind::Right)
    } else {
        None
    }
}

pub fn drag_rect_handle(r: RectF, kind: ControlHandleKind, pt: PointF) -> RectF {
    let mut x0 = r.x;
    let mut y0 = r.y;
    let mut x1 = r.right();
    let mut y1 = r.bottom();

    match kind {
        ControlHandleKind::TopLeft => {
            x0 = pt.x;
            y0 = pt.y;
        }
        ControlHandleKind::Top => {
            y0 = pt.y;
        }
        ControlHandleKind::TopRight => {
            x1 = pt.x;
            y0 = pt.y;
        }
        ControlHandleKind::Right => {
            x1 = pt.x;
        }
        ControlHandleKind::BottomRight => {
            x1 = pt.x;
            y1 = pt.y;
        }
        ControlHandleKind::Bottom => {
            y1 = pt.y;
        }
        ControlHandleKind::BottomLeft => {
            x0 = pt.x;
            y1 = pt.y;
        }
        ControlHandleKind::Left => {
            x0 = pt.x;
        }
        _ => {}
    }

    RectF::from_points(PointF::new(x0, y0), PointF::new(x1, y1))
}

fn points_bounds(mut iter: impl Iterator<Item = PointF>) -> RectF {
    let Some(first) = iter.next() else {
        return RectF::default();
    };
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x;
    let mut max_y = first.y;
    for p in iter {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    RectF::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

fn polyline_hit_test(mut iter: impl Iterator<Item = PointF>, pt: PointF, threshold: f32) -> bool {
    let Some(mut prev) = iter.next() else {
        return false;
    };
    if pt.distance_to(prev) <= threshold {
        return true;
    }
    for cur in iter {
        if point_to_segment_dist(pt, prev, cur) <= threshold {
            return true;
        }
        prev = cur;
    }
    false
}

fn point_to_segment_dist(p: PointF, a: PointF, b: PointF) -> f32 {
    let vx = b.x - a.x;
    let vy = b.y - a.y;
    let len_sq = vx * vx + vy * vy;
    if len_sq < 1e-6 {
        return p.distance_to(a);
    }
    let t = (((p.x - a.x) * vx + (p.y - a.y) * vy) / len_sq).clamp(0.0, 1.0);
    let proj = PointF::new(a.x + t * vx, a.y + t * vy);
    p.distance_to(proj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_resize_hit_test_covers_corners_and_whole_edges() {
        let r = RectF::new(100.0, 100.0, 200.0, 100.0);
        let hit = |x, y| hit_test_rect_resize(r, PointF::new(x, y), 8.0, 12.0);
        assert_eq!(hit(95.0, 96.0), Some(ControlHandleKind::TopLeft));
        assert_eq!(hit(305.0, 205.0), Some(ControlHandleKind::BottomRight));
        // Far from the midpoint dot, but still on the edge.
        assert_eq!(hit(140.0, 103.0), Some(ControlHandleKind::Top));
        assert_eq!(hit(260.0, 196.0), Some(ControlHandleKind::Bottom));
        assert_eq!(hit(94.0, 130.0), Some(ControlHandleKind::Left));
        assert_eq!(hit(306.0, 170.0), Some(ControlHandleKind::Right));
        assert_eq!(hit(200.0, 150.0), None);
        assert_eq!(hit(200.0, 80.0), None);
        assert_eq!(hit(330.0, 150.0), None);
    }

    #[test]
    fn rect_hit_test_and_handle_drag_work_accurately() {
        let mut node = AnnotationNode::Rect {
            id: 1,
            bounds: RectF::new(100.0, 100.0, 80.0, 60.0),
            style: StrokeFillStyle {
                stroke_color: ColorRgba::RED,
                stroke_width: 3.0,
                fill_color: None,
            },
            radius: 4.0,
        };
        assert!(node.hit_test_node(PointF::new(100.0, 130.0), 5.0));
        assert!(!node.hit_test_node(PointF::new(140.0, 130.0), 5.0));

        let handle = node.hit_test_handle(PointF::new(180.0, 160.0), 8.0);
        assert_eq!(handle, Some(ControlHandleKind::BottomRight));

        node.apply_handle_drag(ControlHandleKind::BottomRight, PointF::new(220.0, 200.0));
        assert_eq!(node.bounding_rect(), RectF::new(100.0, 100.0, 120.0, 100.0));

        node.translate(10.0, -20.0);
        assert_eq!(node.bounding_rect(), RectF::new(110.0, 80.0, 120.0, 100.0));
    }

    #[test]
    fn arrow_curve_control_point_updates_hit_test() {
        let mut arrow = AnnotationNode::Arrow {
            id: 2,
            start: PointF::new(0.0, 0.0),
            end: PointF::new(100.0, 0.0),
            ctrl: None,
            style: ArrowStyle {
                color: ColorRgba::BLUE,
                stroke_width: 3.0,
                head_size: 12.0,
            },
        };
        assert!(arrow.hit_test_node(PointF::new(50.0, 1.0), 4.0));
        arrow.apply_handle_drag(ControlHandleKind::ControlPoint, PointF::new(50.0, 80.0));
        assert!(arrow.hit_test_node(PointF::new(50.0, 40.0), 5.0));
        assert!(!arrow.hit_test_node(PointF::new(50.0, 0.0), 4.0));
    }

    #[test]
    fn filter_tools_support_both_brush_and_rect_modes() {
        let anchor = PointF::new(20.0, 20.0);
        let mut mosaic_brush = AnnotationNode::new_interactive(
            ToolKind::Mosaic,
            anchor,
            ColorRgba::RED,
            3.0,
            FilterMode::Brush,
        );
        mosaic_brush.update_interactive_drag(anchor, PointF::new(40.0, 30.0));
        mosaic_brush.update_interactive_drag(anchor, PointF::new(60.0, 50.0));
        match &mosaic_brush {
            AnnotationNode::Mosaic {
                region: FilterRegion::Brush { points, radius },
                ..
            } => {
                assert_eq!(points.len(), 3);
                assert!(*radius >= 8.0);
            }
            other => panic!("expected brush mosaic, got {other:?}"),
        }
        assert!(mosaic_brush.hit_test_node(PointF::new(40.0, 30.0), 4.0));

        let mut blur_rect = AnnotationNode::new_interactive(
            ToolKind::Blur,
            anchor,
            ColorRgba::RED,
            3.0,
            FilterMode::Rect,
        );
        blur_rect.update_interactive_drag(anchor, PointF::new(120.0, 80.0));
        assert_eq!(
            blur_rect.bounding_rect(),
            RectF::new(20.0, 20.0, 100.0, 60.0)
        );
    }

    #[test]
    fn step_stroke_width_respects_bounds_and_stops() {
        assert_eq!(step_stroke_width(3.0, 1), 3.5);
        assert_eq!(step_stroke_width(3.5, -1), 3.0);
        assert_eq!(step_stroke_width(3.0, 0), 3.0);
        assert_eq!(step_stroke_width(1.0, -1), STROKE_WIDTH_MIN);
        assert_eq!(step_stroke_width(0.1, -3), STROKE_WIDTH_MIN);
        assert_eq!(step_stroke_width(24.0, 1), STROKE_WIDTH_MAX);
        assert_eq!(step_stroke_width(99.0, 2), STROKE_WIDTH_MAX);
        assert_eq!(step_stroke_width(f32::NAN, 0), 3.0);
        // Intermediate value snaps cleanly to the next higher/lower stop.
        assert_eq!(step_stroke_width(4.3, 1), 5.0);
        assert_eq!(step_stroke_width(4.3, -1), 4.0);
        assert_eq!(format_stroke_width(1.5), "1.5");
        assert_eq!(format_stroke_width(3.0), "3");
        assert_eq!(format_stroke_width(24.0), "24");
    }

    #[test]
    fn tool_stroke_widths_isolate_tools_and_ignore_unsupported_modes() {
        let mut widths = ToolStrokeWidths::new(3.0);
        assert!(!ToolKind::Select.supports_stroke_width(FilterMode::Brush));
        assert!(ToolKind::Pen.supports_stroke_width(FilterMode::Brush));
        assert!(ToolKind::Mosaic.supports_stroke_width(FilterMode::Brush));
        assert!(!ToolKind::Mosaic.supports_stroke_width(FilterMode::Rect));
        assert!(ToolKind::Blur.supports_stroke_width(FilterMode::Brush));
        assert!(!ToolKind::Blur.supports_stroke_width(FilterMode::Rect));

        // Select and marquee filter mode reject changes.
        assert_eq!(
            widths.step_for(ToolKind::Select, FilterMode::Brush, 1),
            None
        );
        assert_eq!(widths.step_for(ToolKind::Mosaic, FilterMode::Rect, 1), None);
        assert_eq!(widths.step_for(ToolKind::Blur, FilterMode::Rect, -1), None);

        // Adjusting Pen does not disturb Mosaic; switching back preserves each tool's width.
        assert_eq!(
            widths.step_for(ToolKind::Pen, FilterMode::Brush, 2),
            Some(4.0)
        );
        assert_eq!(
            widths.step_for(ToolKind::Mosaic, FilterMode::Brush, 4),
            Some(6.0)
        );
        assert_eq!(widths.width_for(ToolKind::Pen), 4.0);
        assert_eq!(widths.width_for(ToolKind::Mosaic), 6.0);
        assert_eq!(widths.width_for(ToolKind::Arrow), 3.0);

        // Bounds disable further stepping in that direction.
        assert_eq!(
            widths.set_for(ToolKind::Pen, FilterMode::Brush, STROKE_WIDTH_MIN),
            Some(STROKE_WIDTH_MIN)
        );
        assert!(!widths.can_decrease(ToolKind::Pen, FilterMode::Brush));
        assert!(widths.can_increase(ToolKind::Pen, FilterMode::Brush));
        assert_eq!(widths.step_for(ToolKind::Pen, FilterMode::Brush, -1), None);

        assert_eq!(
            widths.set_for(ToolKind::Pen, FilterMode::Brush, STROKE_WIDTH_MAX),
            Some(STROKE_WIDTH_MAX)
        );
        assert!(widths.can_decrease(ToolKind::Pen, FilterMode::Brush));
        assert!(!widths.can_increase(ToolKind::Pen, FilterMode::Brush));
        assert_eq!(widths.step_for(ToolKind::Pen, FilterMode::Brush, 1), None);
    }

    #[test]
    fn wheel_step_accumulator_handles_discrete_and_smooth_scrolls() {
        let mut acc = WheelStepAccumulator::default();
        // Slow macOS mouse-wheel notch (0.1) still produces 1 step.
        assert_eq!(acc.push_line_delta(0.1), 1);
        assert_eq!(acc.push_line_delta(-1.0), -1);
        assert_eq!(
            acc.push_line_delta(10.0),
            WheelStepAccumulator::MAX_STEPS_PER_EVENT
        );
        assert_eq!(acc.push_line_delta(0.0), 0);
        assert_eq!(acc.push_line_delta(f32::NAN), 0);

        // Trackpad smooth deltas accumulate across events and normalize by scale factor.
        assert_eq!(acc.push_pixel_delta(18.0, 2.0), 0); // 9 logical px < 18
        assert_eq!(acc.push_pixel_delta(20.0, 2.0), 1); // 19 logical px -> 1 step, 1 left
        // Direction reversal clears opposite residual immediately.
        assert_eq!(acc.push_pixel_delta(-36.0, 2.0), -1);
        acc.reset();
        assert_eq!(acc.push_pixel_delta(10.0, 1.0), 0);
    }
}
