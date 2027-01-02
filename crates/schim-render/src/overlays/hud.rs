//! Recording controls, saved-file feedback and the stitched preview.
//! All geometry here is in logical units. Only the preview cutout is transparent.

use crate::{
    canvas::{to_kurbo_rect, to_peniko},
    icons::{Icon, draw_icon},
    text::{TextEngine, TextStyle},
    theme::Palette,
    toolbar::panel,
};
use schim_core::{ColorRgba, PointF, RectF, i18n, recording::RecordingClipboardState};
use vello::{
    Scene,
    kurbo::{Affine, Circle, Rect, RoundedRect, Stroke},
    peniko::{Color, Fill},
};

#[cfg(test)]
mod tests;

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
    pub dark: bool,
    pub hovered_button: Option<HudButtonKind>,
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
    pub dark: bool,
    pub hovered_button: Option<RecordingDoneButtonKind>,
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
    pub dark: bool,
    pub hovered_button: Option<ScrollHudButtonKind>,
}

struct Hud<'a> {
    scene: &'a mut Scene,
    text: &'a mut TextEngine,
    tr: Affine,
    pal: Palette,
}

impl<'a> Hud<'a> {
    fn new(scene: &'a mut Scene, text: &'a mut TextEngine, scale: f32, dark: bool) -> Self {
        scene.reset();
        Self {
            scene,
            text,
            tr: Affine::scale(scale.max(0.1).into()),
            pal: Palette::resolve(dark),
        }
    }

    fn rounded(&mut self, rect: RectF, radius: f64, fill: Color) {
        self.scene.fill(
            Fill::NonZero,
            self.tr,
            fill,
            None,
            &RoundedRect::from_rect(to_kurbo_rect(rect), radius),
        );
    }

    /// Shape once at the target size. Allow for wider fallback fonts and
    /// fractional scales without letting one label displace adjacent buttons.
    fn label(&mut self, text: &str, rect: RectF, mut style: TextStyle, center: bool) {
        let mut layout = self.text.build_styled_layout(text, style, None);
        if layout.full_width() > rect.width {
            style.size =
                (style.size * rect.width / layout.full_width() - 0.25).clamp(10., style.size);
            layout = self.text.build_styled_layout(text, style, Some(rect.width));
        }
        let x = if center {
            rect.center().x - layout.full_width() / 2.
        } else {
            rect.x
        };
        let y = rect.center().y - layout.height() / 2.;
        #[cfg(test)]
        assert!(
            layout.height() <= rect.height + 1. && layout.full_width() <= rect.width + 1.,
            "label {text:?}, {} × {} exceeds {rect:?}",
            layout.full_width(),
            layout.height()
        );
        TextEngine::paint(self.scene, &layout, PointF::new(x, y), self.tr);
    }

    fn action(&mut self, rect: RectF, label: &str, primary: bool, hover: bool) {
        let pal = self.pal;
        let (bg, fg) = match (primary, hover) {
            (true, true) => (pal.accent_fill_hover, pal.text_on_accent),
            (true, false) => (pal.accent_fill, pal.text_on_accent),
            (false, true) => (pal.bg_control_hover, pal.text_primary),
            (false, false) => (pal.bg_control, pal.text_primary),
        };
        self.rounded(rect, 7., bg);
        self.label(
            label,
            rect.expanded(-3.),
            TextStyle::new(12., 550, fg),
            true,
        );
    }
}

fn elapsed_label(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h == 0 {
        format!("{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}

pub fn draw_recording_hud(
    scene: &mut Scene,
    view: &RecordingHudView<'_>,
    te: &mut TextEngine,
) -> HudLayout {
    let mut hud = Hud::new(scene, te, view.scale_factor, view.dark);
    let pal = hud.pal;
    let t = i18n::t();
    let (vw, vh) = view.viewport_logical;
    let mid = vh * 0.5;
    let paused = view.supports_pause && view.is_paused;
    let outer = RectF::new(1., 1., vw - 2., vh - 2.);
    panel(hud.scene, outer, pal, hud.tr);
    if paused {
        let accent = to_peniko(pal.badge_pending_fg);
        hud.scene.stroke(
            &Stroke::new(1.5).with_dashes(0., [4., 4.]),
            hud.tr,
            accent,
            None,
            &RoundedRect::from_rect(to_kurbo_rect(outer), 11.),
        );
        for x in [12., 18.] {
            hud.rounded(RectF::new(x, mid - 5., 3., 10.), 1., accent);
        }
    } else {
        hud.scene.fill(
            Fill::NonZero,
            hud.tr,
            Color::from_rgba8(229, 54, 61, 255),
            None,
            &Circle::new((16., f64::from(mid)), 4.5),
        );
    }
    hud.label(
        view.format_label,
        RectF::new(27., 4., 34., vh - 8.),
        TextStyle::new(12., 650, pal.text_primary),
        false,
    );
    let stop = RectF::new(vw - 68., 6., 62., vh - 12.);
    let pause = RectF::new(stop.x - 65., 6., 60., vh - 12.);
    let time_end = if view.supports_pause { pause.x } else { stop.x };
    hud.label(
        &elapsed_label(view.elapsed_secs),
        RectF::new(59., 4., time_end - 64., vh - 8.),
        TextStyle::new(14., 550, pal.text_primary).monospaced(),
        true,
    );
    let red = pal.destructive();
    let color = if view.hovered_button == Some(HudButtonKind::Stop) {
        red.accent_fill_hover
    } else {
        red.accent_fill
    };
    hud.rounded(stop, 7., color);
    hud.rounded(RectF::new(stop.x + 9., mid - 4., 8., 8.), 1.5, Color::WHITE);
    hud.label(
        t.hud_stop,
        RectF::new(stop.x + 19., stop.y, stop.width - 23., stop.height),
        TextStyle::new(12., 600, ColorRgba::WHITE),
        true,
    );
    let mut buttons = Vec::with_capacity(2);
    buttons.push((HudButtonKind::Stop, stop));
    if view.supports_pause {
        hud.action(
            pause,
            if paused { t.hud_resume } else { t.hud_pause },
            false,
            view.hovered_button == Some(HudButtonKind::PauseResume),
        );
        buttons.push((HudButtonKind::PauseResume, pause));
    }
    HudLayout { buttons }
}

fn recording_result(state: RecordingClipboardState, format: &str) -> String {
    let t = i18n::t();
    let template = match state {
        RecordingClipboardState::Saved => t.hud_rec_saved,
        RecordingClipboardState::SavedAndCopied => t.hud_rec_saved_copied,
        RecordingClipboardState::Copied => t.hud_rec_copied,
        RecordingClipboardState::CopySkipped => t.hud_rec_copy_skipped,
        RecordingClipboardState::CopyFailed => t.hud_rec_copy_failed,
    };
    i18n::fill(template, &[&format])
}

pub fn draw_recording_done_hud(
    scene: &mut Scene,
    view: &RecordingDoneHudView<'_>,
    te: &mut TextEngine,
) -> RecordingDoneHudLayout {
    use RecordingDoneButtonKind as B;
    let mut hud = Hud::new(scene, te, view.scale_factor, view.dark);
    let (vw, vh) = view.viewport_logical;
    let pal = hud.pal;
    let t = i18n::t();
    panel(hud.scene, RectF::new(1., 1., vw - 2., vh - 2.), pal, hud.tr);
    let close = RectF::new(vw - 34., 6., 28., vh - 12.);
    let open = RectF::new(close.x - 55., 6., 51., vh - 12.);
    let copy = RectF::new(open.x - 56., 6., 52., vh - 12.);
    let fg = match view.state {
        RecordingClipboardState::CopyFailed => pal.text_status_err,
        RecordingClipboardState::CopySkipped => pal.text_muted,
        _ => pal.text_primary,
    };
    // Every result here has a saved file, even if clipboard publication failed.
    draw_icon(
        hud.scene,
        Icon::Check,
        PointF::new(17., vh / 2.),
        16.,
        to_peniko(pal.text_success),
        hud.tr,
    );
    hud.label(
        &recording_result(view.state, view.format_label),
        RectF::new(29., 4., copy.x - 34., vh - 8.),
        TextStyle::new(11.5, 550, fg),
        false,
    );
    hud.action(
        copy,
        t.hud_rec_copy,
        true,
        view.hovered_button == Some(B::Copy),
    );
    hud.action(
        open,
        t.hud_rec_open,
        false,
        view.hovered_button == Some(B::Open),
    );
    let hovered = view.hovered_button == Some(B::Dismiss);
    if hovered {
        hud.rounded(close, 7., pal.bg_control_hover);
    }
    draw_icon(
        hud.scene,
        Icon::Close,
        close.center(),
        15.,
        if hovered {
            pal.icon_hover
        } else {
            pal.icon_idle
        },
        hud.tr,
    );
    RecordingDoneHudLayout {
        buttons: vec![(B::Copy, copy), (B::Open, open), (B::Dismiss, close)],
    }
}

/// Keep the live thumbnail in the existing base layer. Drawing only around the
/// visible source prevents a translucent panel from tinting the latest rows.
fn scroll_panel(hud: &mut Hud<'_>, size: (f32, f32), preview: RectF, aspect: Option<f32>) {
    let (vw, vh) = size;
    let outline = RoundedRect::new(0.75, 0.75, f64::from(vw - 0.75), f64::from(vh - 0.75), 12.);
    let visible = aspect
        .filter(|a| a.is_finite() && *a > 0.)
        .map_or(0., |a| (preview.width / a).min(preview.height));
    let end = preview.y + visible;
    hud.scene.push_clip_layer(Fill::NonZero, hud.tr, &outline);
    for strip in [
        RectF::new(0., 0., vw, preview.y),
        RectF::new(0., end, vw, vh - end),
        RectF::new(0., preview.y, preview.x, visible),
        RectF::new(preview.right(), preview.y, vw - preview.right(), visible),
    ] {
        if strip.height > 0. {
            hud.scene.fill(
                Fill::NonZero,
                hud.tr,
                hud.pal.bg_card,
                None,
                &to_kurbo_rect(strip),
            );
        }
    }
    if end < preview.bottom() {
        let remainder = Rect::new(
            preview.x.into(),
            end.into(),
            preview.right().into(),
            preview.bottom().into(),
        );
        hud.scene
            .fill(Fill::NonZero, hud.tr, hud.pal.bg_window, None, &remainder);
    }
    if visible == 0. {
        draw_icon(
            hud.scene,
            Icon::ScrollCapture,
            preview.center(),
            26.,
            hud.pal.icon_idle,
            hud.tr,
        );
    }
    hud.scene.stroke(
        &Stroke::new(1.),
        hud.tr,
        hud.pal.border_structural,
        None,
        &to_kurbo_rect(preview),
    );
    hud.scene.pop_layer();
    hud.scene.stroke(
        &Stroke::new(1.),
        hud.tr,
        hud.pal.border_menu,
        None,
        &outline,
    );
}

pub fn draw_scroll_capture_hud(
    scene: &mut Scene,
    view: &ScrollHudView,
    te: &mut TextEngine,
) -> ScrollHudLayout {
    use ScrollHudButtonKind as B;
    let mut hud = Hud::new(scene, te, view.scale_factor, view.dark);
    let (vw, vh) = view.viewport_logical;
    let pal = hud.pal;
    let t = i18n::t();
    let pad = 12.;
    let inner = vw - 2. * pad;
    let preview_rect = RectF::new(pad, 55., inner, (vh - 168.).max(36.));
    scroll_panel(
        &mut hud,
        view.viewport_logical,
        preview_rect,
        view.preview_aspect,
    );

    draw_icon(
        hud.scene,
        Icon::ScrollCapture,
        PointF::new(pad + 8., 19.),
        17.,
        pal.icon_active,
        hud.tr,
    );
    hud.label(
        t.scroll_hud_title,
        RectF::new(pad + 22., 8., inner - 22., 22.),
        TextStyle::new(13., 620, pal.text_heading),
        false,
    );
    let info = i18n::fill(
        t.scroll_hud_status,
        &[
            &view.stitched_width,
            &view.stitched_height,
            &view.frame_count,
        ],
    );
    hud.label(
        &info,
        RectF::new(pad, 30., inner, 19.),
        TextStyle::new(11., 500, pal.text_muted),
        false,
    );
    let note = match view.warning {
        Some(ScrollWarning::TooFast) => t.scroll_hud_nomatch,
        Some(ScrollWarning::Limit) => t.scroll_hud_limit,
        Some(ScrollWarning::Interrupted) => t.scroll_hud_interrupted,
        None => t.scroll_hud_hint,
    };
    let message = RectF::new(pad, vh - 107., inner, 26.);
    let fg = if view.warning.is_some() {
        hud.rounded(message, 6., pal.banner_bg);
        pal.badge_pending_fg
    } else {
        pal.text_muted
    };
    hud.label(
        note,
        message.expanded(-2.),
        TextStyle::new(11.5, 500, fg),
        true,
    );

    let gap = 6.;
    let top = vh - pad - 66.;
    let second = top + 36.;
    let half = (inner - gap) / 2.;
    let third = (inner - gap * 2.) / 3.;
    let mut buttons = Vec::with_capacity(5);
    for (kind, text, rect) in [
        (B::Save, t.scroll_hud_save, RectF::new(pad, top, half, 30.)),
        (
            B::SaveAs,
            t.scroll_hud_save_as,
            RectF::new(pad + half + gap, top, half, 30.),
        ),
        (
            B::Pin,
            t.scroll_hud_pin,
            RectF::new(pad, second, third, 30.),
        ),
        (
            B::Copy,
            t.scroll_hud_copy,
            RectF::new(pad + third + gap, second, third, 30.),
        ),
        (
            B::Cancel,
            t.scroll_hud_cancel,
            RectF::new(pad + (third + gap) * 2., second, third, 30.),
        ),
    ] {
        hud.action(
            rect,
            text,
            kind == B::Copy,
            view.hovered_button == Some(kind),
        );
        buttons.push((kind, rect));
    }
    ScrollHudLayout {
        buttons,
        preview_rect,
    }
}
