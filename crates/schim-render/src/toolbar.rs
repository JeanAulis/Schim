//! Icon-only floating toolbars: the capture / Pin editing bar and the Pin hover bar.
//!
//! Layout is a pure function of the button list and the available width, so the
//! height a Pin window reserves and the bar that gets drawn can never disagree.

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

/// Narrowest width a Pin window takes while editing: tools on one row, the rest on a second.
pub const PIN_TOOLBAR_MIN_WIDTH: f32 = 340.0;

const BUTTON: f32 = 28.0;
const COMPACT_BUTTON: f32 = 22.0;
const STROKE_INDICATOR_WIDTH: f32 = 42.0;
const SWATCH_WIDTH: f32 = 20.0;
const ICON_SIZE: f32 = 18.0;
const COMPACT_ICON_SIZE: f32 = 14.0;
const GAP: f32 = 2.0;
/// Space between two groups; a hairline divider sits in the middle of it.
const GROUP_GAP: f32 = 9.0;
const PAD_X: f32 = 6.0;
const PAD_Y: f32 = 5.0;
const ROW_STEP: f32 = 32.0;
const MIN_BAR_WIDTH: f32 = 220.0;

const SWATCHES: [ColorRgba; 6] = [
    ColorRgba::RED,
    ColorRgba::ORANGE,
    ColorRgba::YELLOW,
    ColorRgba::GREEN,
    ColorRgba::BLUE,
    ColorRgba::WHITE,
];

#[derive(Debug, Clone, Copy)]
enum ItemVisual {
    Icon(Icon),
    CompactIcon(Icon),
    Swatch,
    StrokeValue,
}

#[derive(Debug, Clone, Copy)]
struct Item {
    kind: ToolbarButtonKind,
    visual: ItemVisual,
}

impl Item {
    fn width(self) -> f32 {
        match self.visual {
            ItemVisual::Icon(_) => BUTTON,
            ItemVisual::CompactIcon(_) => COMPACT_BUTTON,
            ItemVisual::Swatch => SWATCH_WIDTH,
            ItemVisual::StrokeValue => STROKE_INDICATOR_WIDTH,
        }
    }

    fn is_swatch(self) -> bool {
        matches!(self.visual, ItemVisual::Swatch)
    }
}

type Group = Vec<Item>;

fn icons<const N: usize>(items: [(ToolbarButtonKind, Icon); N]) -> Group {
    items
        .into_iter()
        .map(|(kind, icon)| Item {
            kind,
            visual: ItemVisual::Icon(icon),
        })
        .collect()
}

fn stroke_width_group() -> Group {
    vec![
        Item {
            kind: ToolbarButtonKind::StrokeDecrease,
            visual: ItemVisual::CompactIcon(Icon::Minus),
        },
        Item {
            kind: ToolbarButtonKind::StrokeIndicator,
            visual: ItemVisual::StrokeValue,
        },
        Item {
            kind: ToolbarButtonKind::StrokeIncrease,
            visual: ItemVisual::CompactIcon(Icon::Plus),
        },
    ]
}

/// Groups shared by both toolbars: drawing tools, contextual options (filter mode or colors),
/// optional stroke-width control, and history.
fn editing_groups(active_tool: ToolKind, filter_mode: FilterMode) -> Vec<Group> {
    use ToolbarButtonKind::{FilterMode as Mode, Redo, Tool, Undo};
    let options_group = if matches!(active_tool, ToolKind::Mosaic | ToolKind::Blur) {
        icons([
            (Mode(FilterMode::Brush), Icon::Freehand),
            (Mode(FilterMode::Rect), Icon::Marquee),
        ])
    } else {
        SWATCHES
            .iter()
            .map(|&c| Item {
                kind: ToolbarButtonKind::ColorSwatch(c),
                visual: ItemVisual::Swatch,
            })
            .collect()
    };
    let mut groups = vec![
        icons([
            (Tool(ToolKind::Select), Icon::Select),
            (Tool(ToolKind::Rect), Icon::Rect),
            (Tool(ToolKind::Ellipse), Icon::Ellipse),
            (Tool(ToolKind::Arrow), Icon::Arrow),
            (Tool(ToolKind::Pen), Icon::Pen),
            (Tool(ToolKind::Highlighter), Icon::Highlighter),
            (Tool(ToolKind::StepCounter), Icon::Step),
            (Tool(ToolKind::Mosaic), Icon::Mosaic),
            (Tool(ToolKind::Blur), Icon::Blur),
            (ToolbarButtonKind::Watermark, Icon::Watermark),
            (Tool(ToolKind::Text), Icon::Text),
        ]),
        options_group,
    ];
    if active_tool.supports_stroke_width(filter_mode) {
        groups.push(stroke_width_group());
    }
    groups.push(icons([(Undo, Icon::Undo), (Redo, Icon::Redo)]));
    groups
}

fn capture_groups(active_tool: ToolKind, filter_mode: FilterMode) -> Vec<Group> {
    use ToolbarButtonKind::{
        Cancel, Copy, Ocr, Pin, RecordGif, RecordMp4, Save, SaveAs, ScrollCapture,
    };
    let mut groups = editing_groups(active_tool, filter_mode);
    groups.push(icons([
        (Pin, Icon::Pin),
        (Ocr, Icon::Ocr),
        (ToolbarButtonKind::Scan, Icon::Scan),
        (ToolbarButtonKind::Translate, Icon::Translate),
        (ScrollCapture, Icon::ScrollCapture),
        (RecordMp4, Icon::Video),
        (RecordGif, Icon::Gif),
    ]));
    // Confirming a capture copies it and closes the overlay, hence the check mark.
    groups.push(icons([
        (Save, Icon::Save),
        (SaveAs, Icon::SaveAs),
        (Copy, Icon::Check),
        (Cancel, Icon::Close),
    ]));
    groups
}

fn pin_groups(active_tool: ToolKind, filter_mode: FilterMode) -> Vec<Group> {
    use ToolbarButtonKind::{Cancel, Copy, Ocr, Save};
    let mut groups = editing_groups(active_tool, filter_mode);
    groups.push(icons([(Ocr, Icon::Ocr)]));
    // In a Pin, copying keeps the window open; `Cancel` means "done editing".
    groups.push(icons([
        (Save, Icon::Save),
        (Copy, Icon::Clipboard),
        (Cancel, Icon::Check),
    ]));
    groups
}

/// Button and divider positions relative to the bar's top-left corner.
struct Arrangement {
    buttons: Vec<(Item, RectF)>,
    /// Top-center of each divider between two groups on the same row.
    dividers: Vec<PointF>,
    width: f32,
    height: f32,
}

/// Flows `groups` into rows no wider than `max_width`. A group moves to the next
/// row as a whole; only a group wider than a full row is split.
fn arrange(groups: &[Group], max_width: f32) -> Arrangement {
    let limit = max_width.max(MIN_BAR_WIDTH) - PAD_X;
    let mut buttons = Vec::new();
    let mut dividers = Vec::new();
    // Right edge of the last button on the current row; `PAD_X` means the row is empty.
    let mut right = PAD_X;
    let mut top = PAD_Y;
    let mut widest = PAD_X;

    for group in groups {
        let Some(first) = group.first() else {
            continue;
        };
        let gap_inside = if first.is_swatch() { 0.0 } else { GAP };
        let group_width: f32 =
            group.iter().map(|i| i.width()).sum::<f32>() + gap_inside * (group.len() - 1) as f32;
        let mut row_empty = right <= PAD_X;

        if !row_empty {
            let needed = if group_width <= limit - PAD_X {
                group_width
            } else {
                first.width()
            };
            if right + GROUP_GAP + needed > limit {
                top += ROW_STEP;
                right = PAD_X;
                row_empty = true;
            } else {
                dividers.push(PointF::new(right + GROUP_GAP * 0.5, top));
            }
        }

        let mut lead = if row_empty { 0.0 } else { GROUP_GAP };
        for &item in group {
            if right + lead + item.width() > limit && right > PAD_X {
                top += ROW_STEP;
                right = PAD_X;
                lead = 0.0;
            }
            let rect = RectF::new(right + lead, top, item.width(), BUTTON);
            right = rect.right();
            widest = widest.max(right);
            buttons.push((item, rect));
            lead = gap_inside;
        }
    }

    Arrangement {
        buttons,
        dividers,
        width: widest + PAD_X,
        height: top + BUTTON + PAD_Y,
    }
}

/// Everything about the editor that changes how the toolbar looks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ToolbarState {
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

/// Places the capture toolbar next to `selection`: below it, else above, else pinned
/// to the bottom of the screen.
pub(crate) fn draw_capture_toolbar(
    scene: &mut Scene,
    viewport: (f32, f32),
    selection: RectF,
    state: &ToolbarState,
    text_engine: &mut TextEngine,
    logical_to_phys: Affine,
) -> ToolbarLayout {
    let (vw, vh) = viewport;
    let arrangement = arrange(
        &capture_groups(state.active_tool, state.filter_mode),
        vw - 16.0,
    );
    let (w, h) = (arrangement.width, arrangement.height);

    let x = if selection.x > 8.0 && selection.x + w <= vw - 8.0 {
        selection.x
    } else {
        (selection.right() - w)
            .max(8.0)
            .min((vw - w - 8.0).max(8.0))
    };
    // Above the selection the bar must also clear the size label drawn there.
    let above_gap = if selection.y > 30.0 { 34.0 } else { 10.0 };
    let y = if selection.bottom() + 10.0 + h <= vh - 6.0 {
        selection.bottom() + 10.0
    } else if selection.y - above_gap - h >= 6.0 {
        selection.y - above_gap - h
    } else {
        (vh - h - 12.0).max(8.0)
    };

    paint(
        scene,
        arrangement,
        PointF::new(x, y),
        state,
        text_engine,
        logical_to_phys,
    )
}

/// Draws the Pin editing toolbar with its top-left corner at `origin`.
pub(crate) fn draw_pin_editing_toolbar(
    scene: &mut Scene,
    origin: PointF,
    max_width: f32,
    state: &ToolbarState,
    text_engine: &mut TextEngine,
    logical_to_phys: Affine,
) -> ToolbarLayout {
    let arrangement = arrange(&pin_groups(state.active_tool, state.filter_mode), max_width);
    paint(
        scene,
        arrangement,
        origin,
        state,
        text_engine,
        logical_to_phys,
    )
}

/// Height the Pin editing toolbar occupies at `max_width` for the default (`Select`) tool.
pub fn estimate_pin_toolbar_height(max_width: f32) -> f32 {
    estimate_pin_toolbar_height_for(max_width, ToolKind::Select, FilterMode::Brush)
}

/// Height the Pin editing toolbar occupies at `max_width` for a specific tool and filter mode.
pub fn estimate_pin_toolbar_height_for(
    max_width: f32,
    active_tool: ToolKind,
    filter_mode: FilterMode,
) -> f32 {
    arrange(&pin_groups(active_tool, filter_mode), max_width).height
}

pub fn bar_background(scene: &mut Scene, rect: RectF, radius: f64, transform: Affine) {
    let shape = RoundedRect::from_rect(to_kurbo_rect(rect), radius);
    scene.fill(
        Fill::NonZero,
        transform,
        Color::from_rgba8(24, 24, 27, 240),
        None,
        &shape,
    );
    scene.stroke(
        &Stroke::new(1.0),
        transform,
        Color::from_rgba8(255, 255, 255, 42),
        None,
        &shape,
    );
}

/// Use the same interaction states for text actions and icon buttons.
pub fn draw_text_action_background(
    scene: &mut Scene,
    rect: RectF,
    active: bool,
    hovered: bool,
    close: bool,
    transform: Affine,
) {
    if active || hovered {
        let fill = if close && hovered {
            CLOSE_HOVER_FILL
        } else if active {
            ACTIVE_FILL
        } else {
            HOVER_FILL
        };
        button_background(scene, rect, fill, transform);
    }
}

fn button_background(scene: &mut Scene, rect: RectF, color: Color, transform: Affine) {
    let shape = RoundedRect::from_rect(to_kurbo_rect(rect), 6.0);
    scene.fill(Fill::NonZero, transform, color, None, &shape);
}

const ICON_COLOR: Color = Color::from_rgba8(255, 255, 255, 235);
const ICON_DISABLED: Color = Color::from_rgba8(255, 255, 255, 76);
const HOVER_FILL: Color = Color::from_rgba8(255, 255, 255, 34);
const ACTIVE_FILL: Color = Color::from_rgba8(59, 130, 246, 230);
const CONFIRM_FILL: Color = Color::from_rgba8(34, 197, 94, 230);
const CONFIRM_HOVER_FILL: Color = Color::from_rgba8(46, 214, 108, 255);
const CLOSE_HOVER_FILL: Color = Color::from_rgba8(239, 68, 68, 210);

fn paint(
    scene: &mut Scene,
    arrangement: Arrangement,
    origin: PointF,
    state: &ToolbarState,
    text_engine: &mut TextEngine,
    transform: Affine,
) -> ToolbarLayout {
    let bar_rect = RectF::new(origin.x, origin.y, arrangement.width, arrangement.height);
    bar_background(scene, bar_rect, 10.0, transform);

    for d in &arrangement.dividers {
        let x = f64::from(origin.x + d.x);
        let y = f64::from(origin.y + d.y);
        scene.stroke(
            &Stroke::new(1.0),
            transform,
            Color::from_rgba8(255, 255, 255, 36),
            None,
            &Line::new((x, y + 6.0), (x, y + f64::from(BUTTON) - 6.0)),
        );
    }

    let mut buttons = Vec::with_capacity(arrangement.buttons.len());
    for (item, local) in arrangement.buttons {
        let rect = RectF::new(
            origin.x + local.x,
            origin.y + local.y,
            local.width,
            local.height,
        );
        let kind = item.kind;
        let hovered = state.hover.is_some_and(|p| rect.contains(p));
        let center = rect.center();

        match item.visual {
            ItemVisual::Swatch => {
                if let ToolbarButtonKind::ColorSwatch(c) = kind {
                    let at = (f64::from(center.x), f64::from(center.y));
                    let radius = if hovered { 7.4 } else { 6.5 };
                    scene.fill(
                        Fill::NonZero,
                        transform,
                        to_peniko(c),
                        None,
                        &Circle::new(at, radius),
                    );
                    if c == state.active_color {
                        scene.stroke(
                            &Stroke::new(1.6),
                            transform,
                            Color::WHITE,
                            None,
                            &Circle::new(at, 9.0),
                        );
                    }
                }
            }
            ItemVisual::StrokeValue => {
                let pill = RoundedRect::from_rect(
                    to_kurbo_rect(RectF::new(
                        rect.x,
                        rect.y + 3.0,
                        rect.width,
                        rect.height - 6.0,
                    )),
                    5.0,
                );
                let pill_fill = if hovered {
                    Color::from_rgba8(255, 255, 255, 28)
                } else {
                    Color::from_rgba8(255, 255, 255, 16)
                };
                scene.fill(Fill::NonZero, transform, pill_fill, None, &pill);

                let ratio = ((state.stroke_width - STROKE_WIDTH_MIN)
                    / (STROKE_WIDTH_MAX - STROKE_WIDTH_MIN))
                    .clamp(0.0, 1.0);
                let dot_r = 2.0 + 4.5 * ratio.sqrt();
                let dot_color = if matches!(state.active_tool, ToolKind::Mosaic | ToolKind::Blur) {
                    ICON_COLOR
                } else {
                    to_peniko(state.active_color)
                };
                scene.fill(
                    Fill::NonZero,
                    transform,
                    dot_color,
                    None,
                    &Circle::new(
                        (f64::from(rect.x + 10.5), f64::from(center.y)),
                        f64::from(dot_r),
                    ),
                );

                let label = format_stroke_width(state.stroke_width);
                let (tw, th) = text_engine.measure_text(&label, 11.0, None);
                let text_area_x = rect.x + 18.0;
                let text_area_w = (rect.width - 20.0).max(12.0);
                text_engine.draw_text(
                    scene,
                    &label,
                    PointF::new(
                        text_area_x + ((text_area_w - tw) * 0.5).max(0.0),
                        center.y - th * 0.52,
                    ),
                    11.0,
                    ColorRgba::new(255, 255, 255, 235),
                    None,
                    transform,
                );
            }
            ItemVisual::Icon(icon) | ItemVisual::CompactIcon(icon) => {
                let icon_size = if matches!(item.visual, ItemVisual::CompactIcon(_)) {
                    COMPACT_ICON_SIZE
                } else {
                    ICON_SIZE
                };
                let enabled = match kind {
                    ToolbarButtonKind::Undo => state.can_undo,
                    ToolbarButtonKind::Redo => state.can_redo,
                    ToolbarButtonKind::StrokeDecrease => {
                        state.stroke_width > STROKE_WIDTH_MIN + 1e-3
                    }
                    ToolbarButtonKind::StrokeIncrease => {
                        state.stroke_width < STROKE_WIDTH_MAX - 1e-3
                    }
                    _ => true,
                };
                let active = matches!(kind, ToolbarButtonKind::Tool(t) if t == state.active_tool)
                    || matches!(kind, ToolbarButtonKind::FilterMode(m) if m == state.filter_mode)
                    || (kind == ToolbarButtonKind::Ocr && state.ocr_mode);
                let fill = if active {
                    Some(ACTIVE_FILL)
                } else if kind == ToolbarButtonKind::Copy {
                    Some(if hovered {
                        CONFIRM_HOVER_FILL
                    } else {
                        CONFIRM_FILL
                    })
                } else if hovered && enabled {
                    Some(if icon == Icon::Close {
                        CLOSE_HOVER_FILL
                    } else {
                        HOVER_FILL
                    })
                } else {
                    None
                };
                if let Some(fill) = fill {
                    button_background(scene, rect, fill, transform);
                }
                let color = if enabled { ICON_COLOR } else { ICON_DISABLED };
                draw_icon(scene, icon, center, icon_size, color, transform);
            }
        }

        buttons.push(ToolbarButtonRect { kind, rect });
    }

    ToolbarLayout { bar_rect, buttons }
}

const PIN_ACTIONS: [(PinActionKind, Icon); 5] = [
    (PinActionKind::EditToggle, Icon::Pen),
    (PinActionKind::OcrToggle, Icon::Ocr),
    (PinActionKind::PassthroughToggle, Icon::Passthrough),
    (PinActionKind::Copy, Icon::Clipboard),
    (PinActionKind::Close, Icon::Close),
];

/// Draws the quick-action bar shown at the top-right of a hovered Pin.
pub(crate) fn draw_pin_action_bar(
    scene: &mut Scene,
    image_width: f32,
    hover: Option<PointF>,
    transform: Affine,
) -> Vec<(PinActionKind, RectF)> {
    const WIDTH: f32 = 24.0;
    const HEIGHT: f32 = 22.0;
    const PAD: f32 = 3.0;
    let count = PIN_ACTIONS.len() as f32;
    let total = count * WIDTH + (count - 1.0) * GAP + PAD * 2.0;
    let x = (image_width - total - 6.0).max(6.0);
    let y = 6.0f32;
    bar_background(
        scene,
        RectF::new(x, y, total, HEIGHT + PAD * 2.0),
        8.0,
        transform,
    );

    let mut buttons = Vec::with_capacity(PIN_ACTIONS.len());
    let mut bx = x + PAD;
    for (kind, icon) in PIN_ACTIONS {
        let rect = RectF::new(bx, y + PAD, WIDTH, HEIGHT);
        if hover.is_some_and(|p| rect.contains(p)) {
            let fill = if kind == PinActionKind::Close {
                CLOSE_HOVER_FILL
            } else {
                HOVER_FILL
            };
            button_background(scene, rect, fill, transform);
        }
        draw_icon(scene, icon, rect.center(), 16.0, ICON_COLOR, transform);
        buttons.push((kind, rect));
        bx += WIDTH + GAP;
    }
    buttons
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlaps(a: RectF, b: RectF) -> bool {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    fn assert_well_formed(groups: &[Group], max_width: f32) {
        let a = arrange(groups, max_width);
        let expected: usize = groups.iter().map(Vec::len).sum();
        assert_eq!(a.buttons.len(), expected, "lost buttons at {max_width}");
        assert!(
            a.width <= max_width.max(MIN_BAR_WIDTH),
            "too wide at {max_width}: {}",
            a.width
        );

        for (i, (_, r)) in a.buttons.iter().enumerate() {
            assert!(
                r.x >= 0.0 && r.y >= 0.0 && r.right() <= a.width && r.bottom() <= a.height,
                "button {i} leaves the bar at {max_width}: {r:?}"
            );
            for (_, other) in &a.buttons[i + 1..] {
                assert!(
                    !overlaps(*r, *other),
                    "overlap at {max_width}: {r:?} {other:?}"
                );
            }
        }
        // A divider always separates two buttons on its own row.
        for d in &a.dividers {
            let row = |r: &RectF| r.y == d.y;
            assert!(a.buttons.iter().any(|(_, r)| row(r) && r.right() < d.x));
            assert!(a.buttons.iter().any(|(_, r)| row(r) && r.x > d.x));
        }
    }

    #[test]
    fn toolbars_lay_out_without_overlap_at_any_width() {
        for tool in [
            ToolKind::Select,
            ToolKind::Pen,
            ToolKind::Mosaic,
            ToolKind::Blur,
        ] {
            for mode in [FilterMode::Brush, FilterMode::Rect] {
                for width in [
                    100.0, 220.0, 300.0, 340.0, 420.0, 640.0, 730.0, 1200.0, 3000.0,
                ] {
                    assert_well_formed(&capture_groups(tool, mode), width);
                    assert_well_formed(&pin_groups(tool, mode), width);
                }
            }
        }
    }

    #[test]
    fn wide_screens_get_a_single_row_and_narrow_pins_get_two() {
        let one_row = BUTTON + PAD_Y * 2.0;
        assert_eq!(
            arrange(&capture_groups(ToolKind::Select, FilterMode::Brush), 1280.0).height,
            one_row
        );
        assert_eq!(
            arrange(&pin_groups(ToolKind::Select, FilterMode::Brush), 1280.0).height,
            one_row
        );
        assert_eq!(
            arrange(&capture_groups(ToolKind::Mosaic, FilterMode::Brush), 1280.0).height,
            one_row
        );
        assert_eq!(
            arrange(&capture_groups(ToolKind::Pen, FilterMode::Brush), 1280.0).height,
            one_row
        );
        assert_eq!(
            estimate_pin_toolbar_height(PIN_TOOLBAR_MIN_WIDTH),
            one_row + ROW_STEP
        );
    }

    #[test]
    fn drawn_pin_toolbar_matches_its_estimate_and_hit_tests_every_button() {
        let mut text_engine = TextEngine::new();
        let state = ToolbarState {
            active_tool: ToolKind::Select,
            filter_mode: FilterMode::Brush,
            active_color: ColorRgba::RED,
            stroke_width: 3.0,
            ocr_mode: false,
            can_undo: false,
            can_redo: false,
            hover: None,
        };
        for width in [PIN_TOOLBAR_MIN_WIDTH, 500.0, 900.0] {
            let layout = draw_pin_editing_toolbar(
                &mut Scene::new(),
                PointF::new(0.0, 100.0),
                width,
                &state,
                &mut text_engine,
                Affine::IDENTITY,
            );
            assert_eq!(layout.bar_rect.height, estimate_pin_toolbar_height(width));
            for b in &layout.buttons {
                assert!(layout.contains(b.rect.center()));
                assert_eq!(layout.hit_test(b.rect.center()), Some(b.kind));
            }
        }
    }

    #[test]
    fn filter_tools_expose_brush_and_rect_mode_buttons() {
        let mut text_engine = TextEngine::new();
        let state = ToolbarState {
            active_tool: ToolKind::Mosaic,
            filter_mode: FilterMode::Brush,
            active_color: ColorRgba::RED,
            stroke_width: 3.0,
            ocr_mode: false,
            can_undo: false,
            can_redo: false,
            hover: None,
        };
        let layout = draw_capture_toolbar(
            &mut Scene::new(),
            (1440.0, 900.0),
            RectF::new(100.0, 100.0, 300.0, 200.0),
            &state,
            &mut text_engine,
            Affine::IDENTITY,
        );
        assert!(
            layout
                .buttons
                .iter()
                .any(|b| b.kind == ToolbarButtonKind::FilterMode(FilterMode::Brush))
        );
        assert!(
            layout
                .buttons
                .iter()
                .any(|b| b.kind == ToolbarButtonKind::FilterMode(FilterMode::Rect))
        );
        assert!(
            layout
                .buttons
                .iter()
                .any(|b| b.kind == ToolbarButtonKind::StrokeDecrease)
        );
        assert!(
            layout
                .buttons
                .iter()
                .any(|b| b.kind == ToolbarButtonKind::StrokeIndicator)
        );
        assert!(
            layout
                .buttons
                .iter()
                .any(|b| b.kind == ToolbarButtonKind::StrokeIncrease)
        );
    }

    #[test]
    fn stroke_controls_only_appear_for_thickness_capable_tools() {
        let has_stroke = |tool: ToolKind, mode: FilterMode| {
            capture_groups(tool, mode)
                .into_iter()
                .flatten()
                .any(|item| item.kind == ToolbarButtonKind::StrokeIndicator)
        };
        assert!(!has_stroke(ToolKind::Select, FilterMode::Brush));
        assert!(has_stroke(ToolKind::Pen, FilterMode::Brush));
        assert!(has_stroke(ToolKind::Mosaic, FilterMode::Brush));
        assert!(!has_stroke(ToolKind::Mosaic, FilterMode::Rect));
        assert!(has_stroke(ToolKind::Blur, FilterMode::Brush));
        assert!(!has_stroke(ToolKind::Blur, FilterMode::Rect));
    }

    #[test]
    fn capture_toolbar_stays_on_screen_and_clears_the_selection() {
        let mut text_engine = TextEngine::new();
        let state = ToolbarState {
            active_tool: ToolKind::Select,
            filter_mode: FilterMode::Brush,
            active_color: ColorRgba::RED,
            stroke_width: 3.0,
            ocr_mode: false,
            can_undo: false,
            can_redo: false,
            hover: None,
        };
        let viewport = (1440.0, 900.0);
        let selections = [
            RectF::new(100.0, 100.0, 300.0, 200.0),  // room below
            RectF::new(1200.0, 700.0, 230.0, 190.0), // bottom-right corner: goes above
        ];
        for sel in selections {
            let bar = draw_capture_toolbar(
                &mut Scene::new(),
                viewport,
                sel,
                &state,
                &mut text_engine,
                Affine::IDENTITY,
            )
            .bar_rect;
            assert!(bar.x >= 0.0 && bar.right() <= viewport.0, "{bar:?}");
            assert!(bar.y >= 0.0 && bar.bottom() <= viewport.1, "{bar:?}");
            assert!(!overlaps(bar, sel), "toolbar covers the selection: {bar:?}");
        }
    }
}
