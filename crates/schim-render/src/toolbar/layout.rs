//! Produce a single set of hit and paint rectangles in logical window units.
//! The document, display scale and pointer do not participate in row packing.

use super::{SWATCHES, ToolbarButtonKind as B, ToolbarButtonRect, ToolbarLayout, ToolbarState};
use crate::tooltip::ToolbarSurface;
use schim_core::{FilterMode, PointF, RectF, ToolKind as T};

pub(super) const PRIMARY: f32 = 42.;
const GAP: f32 = 2.;
const GROUP: f32 = 9.;
const PAD: f32 = 5.;
const BUTTON: f32 = 30.;
const SECONDARY: f32 = 36.;
const STEP: f32 = PRIMARY + 5.;
const MARGIN: f32 = 6.;
const FULL: u8 = 4;

// A command's number is the first width tier in which it stays on the main bar.
// The same lists enumerate the complement in More. No per-group allocations.
type Group = &'static [(B, u8)];
const TOOLS: Group = &[
    (B::Tool(T::Select), 1),
    (B::Tool(T::Rect), 2),
    (B::Tool(T::Ellipse), 3),
    (B::Tool(T::Arrow), 1),
    (B::Tool(T::Pen), 1),
    (B::Tool(T::Highlighter), FULL),
    (B::Tool(T::StepCounter), FULL),
    (B::Tool(T::Mosaic), 2),
    (B::Tool(T::Blur), 3),
    (B::Watermark, FULL),
    (B::Tool(T::Text), 1),
];
const HISTORY: Group = &[(B::Undo, 2), (B::Redo, 2)];
const CAPTURE: [Group; 4] = [
    TOOLS,
    HISTORY,
    &[
        (B::Pin, 3),
        (B::Ocr, 3),
        (B::Scan, FULL),
        (B::Translate, 3),
        (B::ScrollCapture, 3),
        (B::RecordMp4, FULL),
        (B::RecordGif, FULL),
    ],
    &[
        (B::Save, 3),
        (B::SaveAs, FULL),
        (B::Copy, 0),
        (B::Cancel, 0),
    ],
];
const PIN: [Group; 4] = [
    TOOLS,
    HISTORY,
    &[(B::Ocr, 3)],
    &[(B::Save, 3), (B::Copy, 0), (B::Cancel, 0)],
];

impl ToolbarSurface {
    pub(super) fn confirm(self) -> B {
        match self {
            Self::Capture => B::Copy,
            Self::Pin => B::Cancel,
        }
    }

    fn groups(self) -> &'static [Group; 4] {
        match self {
            Self::Capture => &CAPTURE,
            Self::Pin => &PIN,
        }
    }
}

#[derive(Clone, Copy)]
struct Row {
    surface: ToolbarSurface,
    tier: u8,
    confirm_width: f32,
    width: f32,
}

impl Row {
    fn visible(self) -> impl Iterator<Item = (usize, B)> {
        self.surface
            .groups()
            .iter()
            .enumerate()
            .flat_map(move |(group, items)| {
                items
                    .iter()
                    .filter_map(move |&(kind, min)| (min <= self.tier).then_some((group, kind)))
                    .chain((group == 2 && self.tier < FULL).then_some((group, B::More)))
            })
    }

    fn hidden(self) -> impl Iterator<Item = B> {
        self.surface
            .groups()
            .iter()
            .flat_map(|group| group.iter())
            .filter_map(move |&(kind, min)| (min > self.tier).then_some(kind))
    }

    fn walk(self, mut visit: impl FnMut(B, RectF)) -> f32 {
        let mut x = PAD;
        let mut last = None;
        for (group, kind) in self.visible() {
            if let Some(prev) = last {
                x += if group == prev { GAP } else { GROUP };
            }
            let width = if kind == self.surface.confirm() {
                self.confirm_width
            } else {
                BUTTON
            };
            visit(kind, RectF::new(x, 6., width, BUTTON));
            x += width;
            last = Some(group);
        }
        x + PAD
    }

    fn fit(surface: ToolbarSurface, available: f32, confirm_width: f32) -> Self {
        let mut row = Self {
            surface,
            tier: FULL,
            confirm_width,
            width: 0.,
        };
        loop {
            row.width = row.walk(|_, _| {});
            if row.width <= available || row.tier == 0 {
                return row;
            }
            row.tier -= 1;
        }
    }
}

fn property_row(state: &ToolbarState, available: f32, mut visit: impl FnMut(B, RectF)) -> f32 {
    let filter = matches!(state.active_tool, T::Mosaic | T::Blur);
    let width = state.active_tool.supports_stroke_width(state.filter_mode);
    let compact = available < 276.;
    let size = if compact { 20. } else { 25. };
    let gap = if compact { 0. } else { GAP };
    let mut x = PAD;
    if filter {
        for mode in [FilterMode::Brush, FilterMode::Rect] {
            visit(B::FilterMode(mode), RectF::new(x, 4., 34., 28.));
            x += 34. + gap;
        }
    } else {
        for swatch in SWATCHES {
            visit(B::ColorSwatch(swatch), RectF::new(x, 4., size, 28.));
            x += size + gap;
        }
    }
    x -= gap;
    if width {
        x += GROUP;
        for (kind, normal, small) in [
            (B::StrokeDecrease, 24., 18.),
            (B::StrokeIndicator, 45., 33.),
            (B::StrokeIncrease, 24., 18.),
        ] {
            let w = if compact { small } else { normal };
            visit(kind, RectF::new(x, 4., w, 28.));
            x += w + gap;
        }
        x -= gap;
    }
    x + PAD
}

fn capture_origin(
    selection: RectF,
    (vw, vh): (f32, f32),
    width: f32,
    height: f32,
    prefer_top: bool,
) -> PointF {
    let limit_x = (vw - width - MARGIN).max(MARGIN);
    let limit_y = (vh - height - MARGIN).max(MARGIN);
    let x = (selection.center().x - width / 2.).clamp(MARGIN, limit_x);
    let below = selection.bottom() + 10.;
    let above = selection.y - 34. - height; // Leave the physical size badge visible.
    if below <= limit_y {
        return PointF::new(x, below);
    }
    if above >= MARGIN {
        return PointF::new(x, above);
    }
    let left = selection.x - width - 10.;
    let right = selection.right() + 10.;
    if left >= MARGIN || right <= limit_x {
        let y = (selection.center().y - height / 2.).clamp(MARGIN, limit_y);
        return PointF::new(
            if left >= vw - right - width {
                left
            } else {
                right
            },
            y,
        );
    }
    // Full screen: use the edge opposite the last drag endpoint. This preference
    // is latched at selection time, so approaching a button cannot move it.
    let bottom = (selection.bottom() - height - 12.).clamp(MARGIN, limit_y);
    let top = (selection.y + if selection.y <= 30. { 36. } else { 12. }).clamp(MARGIN, limit_y);
    PointF::new(x, if prefer_top { top } else { bottom })
}

pub(super) fn pin_height(available: f32) -> f32 {
    // At the editing minimum of 340, all eleven overflow actions fit in one row.
    // The smaller fallback is useful for a transient resize or a fractional DPI change.
    if available < 338. {
        STEP + SECONDARY + 30.
    } else {
        STEP + SECONDARY
    }
}

pub(super) enum Placement {
    Capture {
        viewport: (f32, f32),
        selection: RectF,
    },
    Pin {
        origin: PointF,
        width: f32,
    },
}

pub(super) fn arrange(
    placement: Placement,
    state: &ToolbarState,
    confirm_width: f32,
) -> ToolbarLayout {
    let (surface, available) = match placement {
        Placement::Capture { viewport, .. } => (ToolbarSurface::Capture, viewport.0 - 2. * MARGIN),
        Placement::Pin { width, .. } => (ToolbarSurface::Pin, width),
    };
    let row = Row::fit(surface, available, confirm_width);
    let expanded = state.controls.expanded && row.tier < FULL;
    let count = if row.tier < FULL {
        row.hidden().count()
    } else {
        0
    };
    let columns = (((available - 8.) / 30.).floor() as usize)
        .max(1)
        .min(count.max(1));
    let rows = count.div_ceil(columns).max(1);
    let secondary_width = if expanded {
        columns as f32 * 30. + 8.
    } else {
        property_row(state, available, |_, _| {})
    };
    let extra = (rows - 1) as f32 * 30.;
    // Reserve enough room for More before it opens. The primary row must stay
    // in the same place through tool, property, focus and overflow transitions.
    let (origin, min_x, max_x) = match placement {
        Placement::Capture {
            viewport,
            selection,
        } => (
            capture_origin(
                selection,
                viewport,
                row.width,
                STEP + SECONDARY + extra,
                state.controls.prefer_top,
            ),
            MARGIN,
            viewport.0 - MARGIN,
        ),
        Placement::Pin { origin, width } => (
            PointF::new(origin.x + (width - row.width) / 2., origin.y),
            origin.x,
            origin.x + width,
        ),
    };
    let primary_rect = RectF::new(origin.x, origin.y, row.width, PRIMARY);
    let mut buttons = Vec::with_capacity(33);
    row.walk(|kind, rect| {
        buttons.push(ToolbarButtonRect::new(
            kind,
            RectF::new(
                origin.x + rect.x,
                origin.y + rect.y,
                rect.width,
                rect.height,
            ),
            state,
        ));
    });
    let anchor = if expanded {
        buttons
            .iter()
            .find(|b| b.kind == B::More)
            .map(|b| b.rect.center().x)
    } else {
        None
    };
    let x = (anchor.unwrap_or(primary_rect.center().x) - secondary_width * 0.5)
        .clamp(min_x, (max_x - secondary_width).max(min_x));
    let y = origin.y + STEP;
    let secondary_rect = RectF::new(
        x,
        y,
        secondary_width,
        SECONDARY + if expanded { extra } else { 0. },
    );
    if expanded {
        for (idx, kind) in row.hidden().enumerate() {
            let rect = RectF::new(
                x + PAD + (idx % columns) as f32 * 30.,
                y + 4. + (idx / columns) as f32 * 30.,
                28.,
                28.,
            );
            buttons.push(ToolbarButtonRect::new(kind, rect, state));
        }
    } else {
        property_row(state, available, |kind, rect| {
            buttons.push(ToolbarButtonRect::new(
                kind,
                RectF::new(x + rect.x, y + rect.y, rect.width, rect.height),
                state,
            ))
        });
    }
    ToolbarLayout {
        bar_rect: primary_rect.union(secondary_rect),
        primary_rect,
        secondary_rect,
        buttons,
        expanded,
    }
}
