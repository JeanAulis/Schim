//! The capture and Pin toolbars share the same hit geometry, history states,
//! focus ring and contextual property row. None of these become document nodes.

mod layout;
#[cfg(test)]
mod tests;

use crate::theme::Palette;
use crate::tooltip::ToolbarSurface;
use layout::Placement;
use schim_core::i18n;
use schim_core::{
    ColorRgba, FilterMode, PointF, RectF, STROKE_WIDTH_MAX, STROKE_WIDTH_MIN, SchimDocument,
    ToolKind, format_stroke_width,
};
use vello::Scene;
use vello::kurbo::{Affine, Circle, Line, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

use crate::canvas::{to_kurbo_rect, to_peniko};
use crate::icons::{Icon, draw_icon};
use crate::overlays::PinActionKind;
use crate::text::TextEngine;

/// Button identifiers inside the floating secondary-edit toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarButtonKind {
    Tool(ToolKind),
    FilterMode(FilterMode),
    ColorSwatch(ColorRgba),
    StrokeDecrease,
    StrokeIndicator,
    StrokeIncrease,
    Undo,
    Redo,
    Pin,
    Ocr,
    Scan,
    Watermark,
    Translate,
    RecordMp4,
    RecordGif,
    ScrollCapture,
    Save,
    SaveAs,
    Copy,
    Cancel,
    More,
}

#[derive(Debug, Clone, Copy)]
pub struct ToolbarButtonRect {
    pub kind: ToolbarButtonKind,
    pub rect: RectF,
    pub enabled: bool,
}

impl ToolbarButtonRect {
    fn new(kind: ToolbarButtonKind, rect: RectF, state: &ToolbarState) -> Self {
        use ToolbarButtonKind as B;
        let enabled = match kind {
            B::Undo => state.can_undo,
            B::Redo => state.can_redo,
            B::StrokeDecrease => state.stroke_width > STROKE_WIDTH_MIN + 1e-3,
            B::StrokeIncrease => state.stroke_width < STROKE_WIDTH_MAX - 1e-3,
            B::StrokeIndicator => false,
            _ => true,
        };
        Self {
            kind,
            rect,
            enabled,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ToolbarControls {
    pub dark: bool,
    pub expanded: bool,
    pub focus: Option<ToolbarButtonKind>,
    pub prefer_top: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ToolbarLayout {
    /// The union is reserved for adjacent floating panels, not for hit testing.
    pub bar_rect: RectF,
    pub primary_rect: RectF,
    pub secondary_rect: RectF,
    pub buttons: Vec<ToolbarButtonRect>,
    pub expanded: bool,
}

impl ToolbarLayout {
    pub(crate) fn tooltip_target(
        &self,
        focus: Option<ToolbarButtonKind>,
        point: Option<PointF>,
    ) -> Option<&ToolbarButtonRect> {
        let target = focus.or_else(|| point.and_then(|pt| self.hit_test(pt)))?;
        self.buttons.iter().find(|b| b.kind == target)
    }

    pub(crate) fn tooltip_anchor(&self, button: RectF) -> RectF {
        RectF::new(
            button.x,
            self.bar_rect.y,
            button.width,
            self.bar_rect.height,
        )
    }

    pub fn hit_test(&self, pt: PointF) -> Option<ToolbarButtonKind> {
        self.buttons
            .iter()
            .find(|b| b.rect.contains(pt))
            .map(|b| b.kind)
    }

    /// Disabled commands still have hover descriptions, but never dispatch.
    pub fn action_at(&self, pt: PointF) -> Option<ToolbarButtonKind> {
        self.buttons
            .iter()
            .find(|b| b.enabled && b.rect.contains(pt))
            .map(|b| b.kind)
    }

    pub fn contains(&self, pt: PointF) -> bool {
        let (main, sub) = (self.primary_rect, self.secondary_rect);
        // Protect the gap between the two rows, but leave the canvas to
        // either side of a narrower property row available for editing.
        !self.buttons.is_empty()
            && (main.contains(pt)
                || sub.contains(pt)
                || (pt.y >= main.bottom()
                    && pt.y < sub.y
                    && pt.x >= main.x.max(sub.x)
                    && pt.x < main.right().min(sub.right())))
    }
}

pub const PIN_TOOLBAR_MIN_WIDTH: f32 = 340.0;

const SWATCHES: [ColorRgba; 6] = [
    ColorRgba::RED,
    ColorRgba::ORANGE,
    ColorRgba::YELLOW,
    ColorRgba::GREEN,
    ColorRgba::BLUE,
    ColorRgba::WHITE,
];

/// Everything about the editor that changes how the toolbar looks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ToolbarState {
    pub controls: ToolbarControls,
    pub active_tool: ToolKind,
    pub filter_mode: FilterMode,
    pub active_color: ColorRgba,
    pub stroke_width: f32,
    pub ocr_mode: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Cursor position in toolbar coordinates, if the cursor is over the window.
    pub hover: Option<PointF>,
}

impl ToolbarState {
    pub fn new(
        doc: &SchimDocument,
        active_tool: ToolKind,
        filter_mode: FilterMode,
        active_color: ColorRgba,
        stroke_width: f32,
        ocr_mode: bool,
        hover: Option<PointF>,
    ) -> Self {
        Self {
            controls: Default::default(),
            active_tool,
            filter_mode,
            active_color,
            stroke_width,
            ocr_mode,
            can_undo: doc.history.can_undo(),
            can_redo: doc.history.can_redo(),
            hover,
        }
    }
}

pub(crate) fn draw_capture_toolbar(
    scene: &mut Scene,
    viewport: (f32, f32),
    selection: RectF,
    state: &ToolbarState,
    text_engine: &mut TextEngine,
    logical_to_phys: Affine,
) -> ToolbarLayout {
    paint(
        scene,
        Placement::Capture {
            viewport,
            selection,
        },
        ToolbarSurface::Capture,
        state,
        text_engine,
        logical_to_phys,
    )
}

pub(crate) fn draw_pin_editing_toolbar(
    scene: &mut Scene,
    origin: PointF,
    max_width: f32,
    state: &ToolbarState,
    text_engine: &mut TextEngine,
    logical_to_phys: Affine,
) -> ToolbarLayout {
    paint(
        scene,
        Placement::Pin {
            origin,
            width: max_width,
        },
        ToolbarSurface::Pin,
        state,
        text_engine,
        logical_to_phys,
    )
}

pub fn estimate_pin_toolbar_height(max_width: f32) -> f32 {
    layout::pin_height(max_width)
}

pub fn estimate_pin_toolbar_height_for(
    max_width: f32,
    _active_tool: ToolKind,
    _filter_mode: FilterMode,
) -> f32 {
    estimate_pin_toolbar_height(max_width)
}

/// Common chrome for translation, barcode and OCR surfaces.
pub fn bar_background(scene: &mut Scene, rect: RectF, dark: bool, transform: Affine) -> ColorRgba {
    let pal = Palette::resolve(dark);
    panel(scene, rect, pal, transform);
    pal.text_primary
}

/// Return the foreground paired with this action state.
pub fn draw_text_action_background(
    scene: &mut Scene,
    rect: RectF,
    active: bool,
    hovered: bool,
    close: bool,
    dark: bool,
    transform: Affine,
) -> ColorRgba {
    let pal = Palette::resolve(dark);
    if close && hovered {
        button_background(scene, rect, pal.destructive().accent_fill, transform);
        ColorRgba::WHITE
    } else if active {
        button_background(scene, rect, pal.bg_sidebar_active, transform);
        pal.text_active
    } else {
        if hovered {
            button_background(scene, rect, pal.bg_control_hover, transform);
        }
        pal.text_primary
    }
}

pub fn draw_action_label(
    scene: &mut Scene,
    te: &mut TextEngine,
    transform: Affine,
    rect: RectF,
    text: &str,
    font: f32,
    color: ColorRgba,
) {
    let width = (rect.width - 16.).max(1.);
    let label = te.build_layout(text, font, color, Some(width));
    let clip = RoundedRect::from_rect(to_kurbo_rect(rect), 6.);
    scene.push_clip_layer(Fill::NonZero, transform, &clip);
    TextEngine::paint(
        scene,
        &label,
        PointF::new(
            rect.x + ((rect.width - label.width()) * 0.5).max(0.),
            rect.y + ((rect.height - label.height()) * 0.5).max(0.),
        ),
        transform,
    );
    scene.pop_layer();
}

fn button_background(scene: &mut Scene, rect: RectF, color: Color, transform: Affine) {
    let shape = RoundedRect::from_rect(to_kurbo_rect(rect), 6.0);
    scene.fill(Fill::NonZero, transform, color, None, &shape);
}

fn icon_for(kind: ToolbarButtonKind, surface: ToolbarSurface) -> Icon {
    use ToolbarButtonKind as B;
    match kind {
        B::Tool(tool) => match tool {
            ToolKind::Select => Icon::Select,
            ToolKind::Rect => Icon::Rect,
            ToolKind::Ellipse => Icon::Ellipse,
            ToolKind::Arrow => Icon::Arrow,
            ToolKind::Pen => Icon::Pen,
            ToolKind::Highlighter => Icon::Highlighter,
            ToolKind::StepCounter => Icon::Step,
            ToolKind::Mosaic => Icon::Mosaic,
            ToolKind::Blur => Icon::Blur,
            ToolKind::Text => Icon::Text,
        },
        B::Watermark => Icon::Watermark,
        B::FilterMode(FilterMode::Brush) => Icon::Freehand,
        B::FilterMode(FilterMode::Rect) => Icon::Marquee,
        B::StrokeDecrease => Icon::Minus,
        B::StrokeIncrease => Icon::Plus,
        B::Undo => Icon::Undo,
        B::Redo => Icon::Redo,
        B::Pin => Icon::Pin,
        B::Ocr => Icon::Ocr,
        B::Scan => Icon::Scan,
        B::Translate => Icon::Translate,
        B::ScrollCapture => Icon::ScrollCapture,
        B::RecordMp4 => Icon::Video,
        B::RecordGif => Icon::Gif,
        B::Save => Icon::Save,
        B::SaveAs => Icon::SaveAs,
        B::Copy if surface == ToolbarSurface::Pin => Icon::Clipboard,
        B::Cancel if surface == ToolbarSurface::Capture => Icon::Close,
        B::Copy | B::Cancel => Icon::Check,
        B::More => Icon::More,
        B::ColorSwatch(_) | B::StrokeIndicator => unreachable!("drawn as values"),
    }
}

pub(crate) fn panel(scene: &mut Scene, rect: RectF, pal: Palette, tr: Affine) {
    let shape = RoundedRect::from_rect(to_kurbo_rect(rect), 11.);
    scene.fill(Fill::NonZero, tr, pal.bg_card, None, &shape);
    scene.stroke(&Stroke::new(1.), tr, pal.border_menu, None, &shape);
}

fn active(kind: ToolbarButtonKind, state: &ToolbarState) -> bool {
    use ToolbarButtonKind as B;
    match kind {
        B::Tool(tool) => tool == state.active_tool && !state.ocr_mode,
        B::FilterMode(mode) => mode == state.filter_mode,
        B::Ocr => state.ocr_mode,
        _ => false,
    }
}

// Avoid a second contour on saturated colors. White and yellow would blend
// into the light panel; saved black ink still needs an edge in dark mode.
fn needs_swatch_edge(color: ColorRgba, dark: bool) -> bool {
    if dark {
        color == ColorRgba::BLACK
    } else {
        matches!(color, ColorRgba::WHITE | ColorRgba::YELLOW)
    }
}

fn draw_width(
    scene: &mut Scene,
    engine: &mut TextEngine,
    state: &ToolbarState,
    rect: RectF,
    pal: Palette,
    tr: Affine,
) {
    let center = rect.center();
    let hovered = state.hover.is_some_and(|pt| rect.contains(pt));
    button_background(
        scene,
        rect,
        if hovered {
            pal.bg_control_hover
        } else {
            pal.bg_control
        },
        tr,
    );
    let value = format_stroke_width(state.stroke_width);
    let label = engine.build_layout(&value, 11., pal.text_primary, None);
    let width = label.full_width();
    let mut offset = 0.;
    if width + 22. <= rect.width {
        let ratio = ((state.stroke_width - STROKE_WIDTH_MIN)
            / (STROKE_WIDTH_MAX - STROKE_WIDTH_MIN))
            .clamp(0., 1.);
        let dot = Circle::new(
            (f64::from(rect.x + 10.), f64::from(center.y)),
            f64::from(2. + 4.5 * ratio.sqrt()),
        );
        let filter = matches!(state.active_tool, ToolKind::Mosaic | ToolKind::Blur);
        let color = if filter {
            pal.icon_idle
        } else {
            to_peniko(state.active_color)
        };
        scene.fill(Fill::NonZero, tr, color, None, &dot);
        if !filter && needs_swatch_edge(state.active_color, state.controls.dark) {
            scene.stroke(&Stroke::new(0.8), tr, pal.icon_idle, None, &dot);
        }
        offset = 8.;
    }
    TextEngine::paint(
        scene,
        &label,
        PointF::new(
            center.x + offset - width / 2.,
            center.y - label.height() / 2.,
        ),
        tr,
    );
}

fn paint(
    scene: &mut Scene,
    placement: Placement,
    surface: ToolbarSurface,
    state: &ToolbarState,
    engine: &mut TextEngine,
    tr: Affine,
) -> ToolbarLayout {
    use ToolbarButtonKind as B;
    let pal = Palette::resolve(state.controls.dark);
    let strings = i18n::t();
    let action = match surface {
        ToolbarSurface::Capture => strings.toolbar_copy,
        ToolbarSurface::Pin => strings.toolbar_done,
    };
    let label_width = engine
        .toolbar_label(action, pal.text_on_accent)
        .full_width()
        .ceil();
    let layout = layout::arrange(placement, state, (label_width + 46.).max(80.));
    panel(scene, layout.primary_rect, pal, tr);
    panel(scene, layout.secondary_rect, pal, tr);
    let mut previous: Option<RectF> = None;
    for &ToolbarButtonRect {
        kind,
        rect,
        enabled,
    } in &layout.buttons
    {
        let center = rect.center();
        if let Some(prev) = previous
            && prev.y == rect.y
            && rect.x - prev.right() >= 8.
        {
            let x = f64::from((prev.right() + rect.x) * 0.5);
            let y = f64::from(center.y);
            scene.stroke(
                &Stroke::new(1.),
                tr,
                pal.border_structural,
                None,
                &Line::new((x, y - 9.), (x, y + 9.)),
            );
        }
        previous = Some(rect);
        let hovered =
            state.controls.focus.is_none() && state.hover.is_some_and(|pt| rect.contains(pt));
        let focused = enabled && state.controls.focus == Some(kind);
        if focused {
            let outline = RoundedRect::from_rect(to_kurbo_rect(rect.expanded(1.)), 7.);
            scene.stroke(
                &Stroke::new(1.5),
                tr,
                pal.accent_focus_border,
                None,
                &outline,
            );
        }
        match kind {
            B::ColorSwatch(color) => {
                let at = (f64::from(center.x), f64::from(center.y));
                let dot = Circle::new(at, if hovered { 7.5 } else { 6.5 });
                scene.fill(Fill::NonZero, tr, to_peniko(color), None, &dot);
                if needs_swatch_edge(color, state.controls.dark) {
                    scene.stroke(&Stroke::new(0.8), tr, pal.icon_idle, None, &dot);
                }
                if color == state.active_color {
                    scene.stroke(
                        &Stroke::new(1.6),
                        tr,
                        pal.icon_idle,
                        None,
                        &Circle::new(at, 9.),
                    );
                }
            }
            B::StrokeIndicator => draw_width(scene, engine, state, rect, pal, tr),
            _ if kind == surface.confirm() => {
                button_background(
                    scene,
                    rect,
                    if hovered {
                        pal.accent_fill_hover
                    } else {
                        pal.accent_fill
                    },
                    tr,
                );
                let start = center.x - (label_width + 20.) / 2.;
                draw_icon(
                    scene,
                    Icon::Check,
                    PointF::new(start + 8., center.y),
                    16.,
                    to_peniko(pal.text_on_accent),
                    tr,
                );
                let label = engine.toolbar_label(action, pal.text_on_accent);
                TextEngine::paint(
                    scene,
                    label,
                    PointF::new(start + 20., center.y - label.height() / 2.),
                    tr,
                );
            }
            _ => {
                let selected = active(kind, state)
                    || (kind == B::More
                        && (layout.expanded
                            || !layout.buttons.iter().any(|b| {
                                active(b.kind, state) && !matches!(b.kind, B::FilterMode(_))
                            })));
                let icon = icon_for(kind, surface);
                let color = if !enabled {
                    pal.icon_idle.multiply_alpha(0.36)
                } else if hovered && icon == Icon::Close {
                    button_background(scene, rect, pal.destructive().accent_fill, tr);
                    Color::WHITE
                } else if selected {
                    button_background(scene, rect, pal.bg_sidebar_active, tr);
                    pal.icon_active
                } else {
                    if hovered {
                        button_background(scene, rect, pal.bg_control_hover, tr);
                    }
                    pal.icon_idle
                };
                draw_icon(scene, icon, center, 17., color, tr);
            }
        }
    }
    layout
}

const PIN_ACTIONS: [(PinActionKind, Icon); 5] = [
    (PinActionKind::EditToggle, Icon::Pen),
    (PinActionKind::OcrToggle, Icon::Ocr),
    (PinActionKind::PassthroughToggle, Icon::Passthrough),
    (PinActionKind::Copy, Icon::Clipboard),
    (PinActionKind::Close, Icon::Close),
];

/// Reflow a tiny Pin within its existing image. Never change its document,
/// zoom, screen anchor or window dimensions in response to hover.
pub(crate) fn draw_pin_action_bar(
    scene: &mut Scene,
    size: (f32, f32),
    hover: Option<PointF>,
    dark: bool,
    tr: Affine,
) -> (RectF, Vec<(PinActionKind, RectF)>) {
    let (w, h) = size;
    let pal = Palette::resolve(dark);
    let spacious = w >= 193. && h >= 54.;
    let inset = if spacious { 6. } else { 1. };
    let pad = inset;
    let mut best = (1, 1, 0.);
    for columns in (1..=PIN_ACTIONS.len()).rev() {
        let rows = PIN_ACTIONS.len().div_ceil(columns);
        let width = (w - 2. * (inset + pad) + 2.) / columns as f32 - 2.;
        let height = (h - 2. * (inset + pad) + 2.) / rows as f32 - 2.;
        let side = width.min(height).min(30.);
        if side > best.2 {
            best = (columns, rows, side);
        }
    }
    let (columns, rows, side) = best;
    if side <= 0. {
        return (RectF::default(), Vec::new());
    }
    let length = |n| n as f32 * (side + 2.) - 2. + 2. * pad;
    let separator = if spacious { 11. } else { 0. };
    let width = length(columns) + separator;
    let x = w - width - inset;
    let bar = RectF::new(x, inset, width, length(rows));
    panel(scene, bar, pal, tr);
    if spacious {
        let sx = f64::from(bar.right() - pad - side - 1. - separator * 0.5);
        let sy = f64::from(bar.center().y);
        scene.stroke(
            &Stroke::new(1.),
            tr,
            pal.border_structural,
            None,
            &Line::new((sx, sy - 9.), (sx, sy + 9.)),
        );
    }
    let mut buttons = Vec::with_capacity(PIN_ACTIONS.len());
    for (i, (kind, icon)) in PIN_ACTIONS.into_iter().enumerate() {
        let rect = RectF::new(
            x + pad
                + (i % columns) as f32 * (side + 2.)
                + if kind == PinActionKind::Close {
                    separator
                } else {
                    0.
                },
            inset + pad + (i / columns) as f32 * (side + 2.),
            side,
            side,
        );
        let mut color = pal.icon_idle;
        if hover.is_some_and(|p| rect.contains(p)) {
            let fill = if kind == PinActionKind::Close {
                color = Color::WHITE;
                pal.destructive().accent_fill
            } else {
                pal.bg_control_hover
            };
            button_background(scene, rect, fill, tr);
        }
        draw_icon(scene, icon, rect.center(), (side * 0.8).min(17.), color, tr);
        buttons.push((kind, rect));
    }
    (bar, buttons)
}
