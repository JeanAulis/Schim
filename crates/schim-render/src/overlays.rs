//! Renderers for Live-Text OCR overlay, vector-sharp Pin windows, and Recording HUD.

use schim_core::i18n;
use schim_core::recording::RecordingClipboardState;
use schim_core::{
    ColorRgba, FilterMode, NodeId, OcrDocument, PointF, RectF, SchimDocument, ShortcutConfig,
    ToolKind,
};
use vello::Scene;
use vello::kurbo::{Affine, Circle, Rect, RoundedRect, Stroke};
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
        layout.action_buttons = draw_pin_action_bar(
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

pub const RECORDING_DONE_HUD_WIDTH: f32 = 340.0;
pub const RECORDING_DONE_HUD_HEIGHT: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingDoneButtonKind {
    Copy,
    Open,
    Dismiss,
}

#[derive(Debug, Clone, Default)]
pub struct RecordingDoneHudLayout {
    pub buttons: Vec<(RecordingDoneButtonKind, RectF)>,
}

impl RecordingDoneHudLayout {
    pub fn hit_test(&self, pt: PointF) -> Option<RecordingDoneButtonKind> {
        self.buttons
            .iter()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
    }
}

pub struct RecordingDoneHudView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub format_label: &'a str,
    pub state: RecordingClipboardState,
    pub hovered_button: Option<RecordingDoneButtonKind>,
}

/// Renders the compact post-recording completion pill with Copy / Open / Dismiss actions.
pub fn draw_recording_done_hud(
    scene: &mut Scene,
    view: &RecordingDoneHudView<'_>,
    text_engine: &mut TextEngine,
) -> RecordingDoneHudLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let ui_to_phys = Affine::scale(f64::from(view.scale_factor.max(0.1)));

    let bg = RoundedRect::new(1.0, 1.0, f64::from(vw - 1.0), f64::from(vh - 1.0), 10.0);
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(24, 24, 27, 242),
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

    let dot_color = match view.state {
        RecordingClipboardState::SavedAndCopied | RecordingClipboardState::Copied => {
            Color::from_rgba8(34, 197, 94, 255)
        }
        RecordingClipboardState::Saved => Color::from_rgba8(56, 189, 248, 255),
        RecordingClipboardState::CopyFailed => Color::from_rgba8(245, 158, 11, 255),
    };
    let dot = Circle::new((16.0, f64::from(vh * 0.5)), 4.5);
    scene.fill(Fill::NonZero, ui_to_phys, dot_color, None, &dot);

    let t = i18n::t();
    let status_template = match view.state {
        RecordingClipboardState::Saved => t.hud_rec_saved,
        RecordingClipboardState::SavedAndCopied => t.hud_rec_saved_copied,
        RecordingClipboardState::Copied => t.hud_rec_copied,
        RecordingClipboardState::CopyFailed => t.hud_rec_copy_failed,
    };
    let status_label = i18n::fill(status_template, &[&view.format_label]);

    let pad_r = 8.0;
    let gap = 6.0;
    let btn_h = vh - 12.0;
    let btn_y = 6.0;
    let dismiss_w = 24.0;
    let open_w = 50.0;
    let copy_w = 50.0;

    let dismiss_rect = RectF::new(vw - pad_r - dismiss_w, btn_y, dismiss_w, btn_h);
    let open_rect = RectF::new(dismiss_rect.x - gap - open_w, btn_y, open_w, btn_h);
    let copy_rect = RectF::new(open_rect.x - gap - copy_w, btn_y, copy_w, btn_h);

    let label_max_w = (copy_rect.x - 36.0).max(60.0);
    text_engine.draw_text(
        scene,
        &status_label,
        PointF::new(28.0, vh * 0.5 - 7.5),
        11.5,
        ColorRgba::WHITE,
        Some(label_max_w),
        ui_to_phys,
    );

    let mut buttons = Vec::with_capacity(3);
    let specs = [
        (
            RecordingDoneButtonKind::Copy,
            copy_rect,
            t.hud_rec_copy,
            Color::from_rgba8(37, 99, 235, 240),
            Color::from_rgba8(59, 130, 246, 250),
        ),
        (
            RecordingDoneButtonKind::Open,
            open_rect,
            t.hud_rec_open,
            Color::from_rgba8(63, 63, 70, 235),
            Color::from_rgba8(82, 82, 91, 245),
        ),
        (
            RecordingDoneButtonKind::Dismiss,
            dismiss_rect,
            "×",
            Color::from_rgba8(63, 63, 70, 175),
            Color::from_rgba8(82, 82, 91, 235),
        ),
    ];

    for (kind, rect, label, fill, hover_fill) in specs {
        let color = if view.hovered_button == Some(kind) {
            hover_fill
        } else {
            fill
        };
        let rr = RoundedRect::from_rect(to_kurbo_rect(rect), 6.0);
        scene.fill(Fill::NonZero, ui_to_phys, color, None, &rr);
        let (tw, _) = text_engine.measure_text(label, 11.0, None);
        text_engine.draw_text(
            scene,
            label,
            PointF::new(rect.x + (rect.width - tw) * 0.5, rect.y + 6.0),
            11.0,
            ColorRgba::WHITE,
            None,
            ui_to_phys,
        );
        buttons.push((kind, rect));
    }

    RecordingDoneHudLayout { buttons }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollHudButtonKind {
    Pin,
    Save,
    SaveAs,
    Copy,
    Cancel,
}

#[derive(Debug, Clone, Default)]
pub struct ScrollHudLayout {
    pub buttons: Vec<(ScrollHudButtonKind, RectF)>,
    /// Logical rectangle reserved for the live stitched preview thumbnail (rendered via `BaseDraw`).
    pub preview_rect: RectF,
}

impl ScrollHudLayout {
    pub fn hit_test(&self, pt: PointF) -> Option<ScrollHudButtonKind> {
        self.buttons
            .iter()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScrollWarning {
    TooFast,
    Limit,
    Interrupted,
}

pub struct ScrollHudView {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub stitched_width: u32,
    pub stitched_height: u32,
    pub frame_count: u32,
    pub preview_aspect: Option<f32>,
    pub warning: Option<ScrollWarning>,
}

/// Renders the compact floating side panel shown while manually scrolling for a long screenshot:
/// status header + transparent cutout for the live preview `BaseDraw` + Save/Copy/Cancel buttons.
pub fn draw_scroll_capture_hud(
    scene: &mut Scene,
    view: &ScrollHudView,
    text_engine: &mut TextEngine,
) -> ScrollHudLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let ui_to_phys = Affine::scale(f64::from(view.scale_factor.max(0.1)));

    let pad = 8.0;
    let header_h = 34.0;
    let footer_h = 74.0;
    let preview_rect = RectF::new(
        pad,
        header_h,
        (vw - pad * 2.0).max(40.0),
        (vh - header_h - footer_h).max(40.0),
    );

    let panel_bg = Color::from_rgba8(24, 24, 27, 242);
    if let Some(aspect) = view.preview_aspect {
        // Leave `preview_rect` transparent so the `BaseDraw` thumbnail behind the scene shows
        // through cleanly without alpha haze.
        let top = RectF::new(0.0, 0.0, vw, preview_rect.y);
        // Close the cutout at the actual image edge while the thumbnail is short.
        let visible_h = (preview_rect.width / aspect).min(preview_rect.height);
        let bottom_y = preview_rect.y + visible_h;
        let bottom = RectF::new(0.0, bottom_y, vw, vh - bottom_y);
        let left = RectF::new(0.0, preview_rect.y, preview_rect.x, visible_h);
        let right = RectF::new(
            preview_rect.right(),
            preview_rect.y,
            vw - preview_rect.right(),
            visible_h,
        );
        for strip in [top, bottom, left, right] {
            scene.fill(
                Fill::NonZero,
                ui_to_phys,
                panel_bg,
                None,
                &to_kurbo_rect(strip),
            );
        }
    } else {
        let bg = RoundedRect::new(1.0, 1.0, f64::from(vw - 1.0), f64::from(vh - 1.0), 10.0);
        scene.fill(Fill::NonZero, ui_to_phys, panel_bg, None, &bg);
        let placeholder = RoundedRect::from_rect(to_kurbo_rect(preview_rect), 6.0);
        scene.fill(
            Fill::NonZero,
            ui_to_phys,
            Color::from_rgba8(39, 39, 42, 220),
            None,
            &placeholder,
        );
    }

    // Outer frame + preview inner hairline border.
    let outer = RoundedRect::new(0.75, 0.75, f64::from(vw - 0.75), f64::from(vh - 0.75), 10.0);
    scene.stroke(
        &Stroke::new(1.2),
        ui_to_phys,
        Color::from_rgba8(255, 255, 255, 48),
        None,
        &outer,
    );
    let preview_border = to_kurbo_rect(preview_rect);
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        Color::from_rgba8(255, 255, 255, 42),
        None,
        &preview_border,
    );

    let dot_color = if view.warning.is_some() {
        Color::from_rgba8(245, 158, 11, 255)
    } else {
        Color::from_rgba8(34, 197, 94, 255)
    };
    let dot = Circle::new((16.0, f64::from(header_h * 0.5)), 4.5);
    scene.fill(Fill::NonZero, ui_to_phys, dot_color, None, &dot);

    let t = i18n::t();
    let status = if let Some(warning) = view.warning {
        match warning {
            ScrollWarning::TooFast => t.scroll_hud_nomatch,
            ScrollWarning::Limit => t.scroll_hud_limit,
            ScrollWarning::Interrupted => t.scroll_hud_interrupted,
        }
        .to_string()
    } else if view.frame_count <= 1 {
        t.scroll_hud_hint.to_string()
    } else {
        i18n::fill(
            t.scroll_hud_status,
            &[
                &view.stitched_width,
                &view.stitched_height,
                &view.frame_count,
            ],
        )
    };
    let status_color = if view.warning.is_some() {
        ColorRgba::rgb(251, 191, 36)
    } else {
        ColorRgba::WHITE
    };
    text_engine.draw_text(
        scene,
        &status,
        PointF::new(26.0, header_h * 0.5 - 7.5),
        11.5,
        status_color,
        Some(vw - 34.0),
        ui_to_phys,
    );

    let mut buttons = Vec::new();
    let btn_h = 28.0;
    let gap = 6.0;
    let top_row_y = vh - footer_h + (footer_h - (btn_h * 2.0 + gap)) * 0.5;
    let bottom_row_y = top_row_y + btn_h + gap;
    let inner_w = vw - pad * 2.0;
    let btn_w = ((inner_w - gap) / 2.0).max(52.0);

    let save_rect = RectF::new(pad, top_row_y, btn_w, btn_h);
    let save_as_rect = RectF::new(save_rect.right() + gap, top_row_y, btn_w, btn_h);
    let btn_w = (inner_w - 2.0 * gap) / 3.0;
    let pin_rect = RectF::new(pad, bottom_row_y, btn_w, btn_h);
    let copy_rect = RectF::new(pin_rect.right() + gap, bottom_row_y, btn_w, btn_h);
    let cancel_rect = RectF::new(copy_rect.right() + gap, bottom_row_y, btn_w, btn_h);

    let specs = [
        (
            ScrollHudButtonKind::Save,
            save_rect,
            t.scroll_hud_save,
            Color::from_rgba8(63, 63, 70, 235),
        ),
        (
            ScrollHudButtonKind::SaveAs,
            save_as_rect,
            t.scroll_hud_save_as,
            Color::from_rgba8(63, 63, 70, 235),
        ),
        (
            ScrollHudButtonKind::Pin,
            pin_rect,
            t.scroll_hud_pin,
            Color::from_rgba8(63, 63, 70, 235),
        ),
        (
            ScrollHudButtonKind::Copy,
            copy_rect,
            t.scroll_hud_copy,
            Color::from_rgba8(37, 99, 235, 240),
        ),
        (
            ScrollHudButtonKind::Cancel,
            cancel_rect,
            t.scroll_hud_cancel,
            Color::from_rgba8(63, 63, 70, 235),
        ),
    ];

    for (kind, rect, label, fill) in specs {
        let rr = RoundedRect::from_rect(to_kurbo_rect(rect), 6.0);
        scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
        let (tw, _) = text_engine.measure_text(label, 11.5, None);
        text_engine.draw_text(
            scene,
            label,
            PointF::new(rect.x + (rect.width - tw) * 0.5, rect.y + 6.5),
            11.5,
            ColorRgba::WHITE,
            None,
            ui_to_phys,
        );
        buttons.push((kind, rect));
    }

    ScrollHudLayout {
        buttons,
        preview_rect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_capture_hud_lays_out_and_hit_tests_save_save_as_copy_and_cancel() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let view = ScrollHudView {
            viewport_logical: (224.0, 340.0),
            scale_factor: 2.0,
            stitched_width: 800,
            stitched_height: 2400,
            frame_count: 6,
            preview_aspect: Some(0.5),
            warning: None,
        };
        let layout = draw_scroll_capture_hud(&mut scene, &view, &mut text_engine);
        for warning in [ScrollWarning::Limit, ScrollWarning::Interrupted] {
            let warned = draw_scroll_capture_hud(
                &mut scene,
                &ScrollHudView {
                    warning: Some(warning),
                    ..view
                },
                &mut text_engine,
            );
            assert_eq!(warned.buttons, layout.buttons);
        }
        assert_eq!(layout.buttons.len(), 5);
        for kind in [
            ScrollHudButtonKind::Pin,
            ScrollHudButtonKind::Save,
            ScrollHudButtonKind::SaveAs,
            ScrollHudButtonKind::Copy,
            ScrollHudButtonKind::Cancel,
        ] {
            let (_, rect) = layout
                .buttons
                .iter()
                .find(|(k, _)| *k == kind)
                .unwrap_or_else(|| panic!("missing scroll HUD button {kind:?}"));
            assert!(rect.x >= 0.0 && rect.right() <= 224.0);
            assert!(rect.y >= layout.preview_rect.bottom() && rect.bottom() <= 340.0);
            assert_eq!(layout.hit_test(rect.center()), Some(kind));
        }
        // Buttons must not overlap one another.
        for (i, (_, a)) in layout.buttons.iter().enumerate() {
            for (_, b) in &layout.buttons[i + 1..] {
                let overlaps =
                    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom();
                assert!(!overlaps, "scroll HUD buttons overlap: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn recording_done_hud_lays_out_distinct_buttons_for_all_states() {
        let mut scene = Scene::new();
        let mut text_engine = TextEngine::new();
        let states = [
            RecordingClipboardState::Saved,
            RecordingClipboardState::SavedAndCopied,
            RecordingClipboardState::Copied,
            RecordingClipboardState::CopyFailed,
        ];
        for state in states {
            let layout = draw_recording_done_hud(
                &mut scene,
                &RecordingDoneHudView {
                    viewport_logical: (RECORDING_DONE_HUD_WIDTH, RECORDING_DONE_HUD_HEIGHT),
                    scale_factor: 2.0,
                    format_label: "MP4",
                    state,
                    hovered_button: Some(RecordingDoneButtonKind::Copy),
                },
                &mut text_engine,
            );
            assert_eq!(layout.buttons.len(), 3);
            for (kind, rect) in &layout.buttons {
                let center = PointF::new(rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
                assert_eq!(layout.hit_test(center), Some(*kind));
            }
        }
    }
}
