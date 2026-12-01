//! Pure-GPU (vello + parley) shortcut settings panel renderer.

use schim_core::i18n;
use schim_core::{ColorRgba, PointF, RectF, ShortcutConfig, ShortcutSlot};
use vello::kurbo::{Affine, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};
use vello::Scene;

use crate::canvas::to_kurbo_rect;
use crate::text::TextEngine;

pub const SETTINGS_WINDOW_WIDTH: f32 = 540.0;
pub const SETTINGS_WINDOW_HEIGHT: f32 = 580.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsButtonKind {
    SlotPill(ShortcutSlot),
    ResetDefaults,
    OpenConfigFile,
    ReloadFromDisk,
    Close,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsLayout {
    pub buttons: Vec<(SettingsButtonKind, RectF)>,
}

impl SettingsLayout {
    pub fn hit_test(&self, pt: PointF) -> Option<SettingsButtonKind> {
        self.buttons
            .iter()
            .rev()
            .find(|(_, r)| r.contains(pt))
            .map(|(k, _)| *k)
    }
}

pub struct SettingsPanelView<'a> {
    pub viewport_logical: (f32, f32),
    pub scale_factor: f32,
    pub shortcuts: &'a ShortcutConfig,
    pub recording_slot: Option<ShortcutSlot>,
    pub hovered_button: Option<SettingsButtonKind>,
    pub os_conflict_slots: &'a [ShortcutSlot],
    pub status_message: &'a str,
    pub status_is_error: bool,
}

/// Renders the dark macOS-style Shortcut Settings panel using `vello + parley`.
pub fn draw_settings_panel(
    scene: &mut Scene,
    view: &SettingsPanelView<'_>,
    text_engine: &mut TextEngine,
) -> SettingsLayout {
    scene.reset();
    let (vw, vh) = view.viewport_logical;
    let ui_to_phys = Affine::scale(f64::from(view.scale_factor.max(0.1)));

    // Full background
    let bg = Rect::new(0.0, 0.0, f64::from(vw), f64::from(vh));
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(24, 24, 27, 255),
        None,
        &bg,
    );

    let pad_x = 22.0f32;
    let content_w = (vw - pad_x * 2.0).max(200.0);

    // Header
    text_engine.draw_text(
        scene,
        i18n::t().settings_heading,
        PointF::new(pad_x, 18.0),
        16.0,
        ColorRgba::WHITE,
        None,
        ui_to_phys,
    );
    text_engine.draw_text(
        scene,
        i18n::t().settings_subtitle,
        PointF::new(pad_x, 42.0),
        11.0,
        ColorRgba::new(161, 161, 170, 255),
        None,
        ui_to_phys,
    );

    let mut layout = SettingsLayout::default();
    let mut y = 68.0f32;

    y = draw_slot_section(
        scene,
        text_engine,
        view,
        &mut layout,
        ui_to_phys,
        pad_x,
        y,
        content_w,
        i18n::t().settings_global_section,
        &ShortcutSlot::GLOBAL_SLOTS,
    );

    y += 14.0;

    let _end_y = draw_slot_section(
        scene,
        text_engine,
        view,
        &mut layout,
        ui_to_phys,
        pad_x,
        y,
        content_w,
        i18n::t().settings_local_section,
        &ShortcutSlot::LOCAL_SLOTS,
    );

    // Status line above footer
    let status_y = (vh - 70.0).max(y + 10.0);
    if !view.status_message.is_empty() {
        let color = if view.status_is_error {
            ColorRgba::new(248, 113, 113, 255)
        } else {
            ColorRgba::new(52, 211, 153, 255)
        };
        text_engine.draw_text(
            scene,
            view.status_message,
            PointF::new(pad_x, status_y),
            11.5,
            color,
            Some(content_w),
            ui_to_phys,
        );
    }

    // Footer buttons
    let footer_y = vh - 42.0;
    let footer_h = 28.0;
    let t = i18n::t();
    let footer_specs: [(SettingsButtonKind, &str, f32, bool); 4] = [
        (SettingsButtonKind::ResetDefaults, t.settings_btn_reset, 78.0, false),
        (SettingsButtonKind::OpenConfigFile, t.settings_btn_open_config, 118.0, false),
        (SettingsButtonKind::ReloadFromDisk, t.settings_btn_reload, 78.0, false),
        (SettingsButtonKind::Close, t.settings_btn_done, 64.0, true),
    ]
    .map(|(kind, label, min_w, primary): (SettingsButtonKind, &str, f32, bool)| {
        let (tw, _) = text_engine.measure_text(label, 12.0, None);
        (kind, label, min_w.max(tw + 24.0), primary)
    });

    let mut fx = pad_x;
    for (idx, (kind, label, bw, primary)) in footer_specs.into_iter().enumerate() {
        if idx == 3 {
            fx = (vw - pad_x - bw).max(fx + 8.0);
        }
        let rect = RectF::new(fx, footer_y, bw, footer_h);
        let hovered = view.hovered_button == Some(kind);
        let fill = if primary {
            if hovered {
                Color::from_rgba8(59, 130, 246, 255)
            } else {
                Color::from_rgba8(37, 99, 235, 255)
            }
        } else if hovered {
            Color::from_rgba8(63, 63, 70, 255)
        } else {
            Color::from_rgba8(39, 39, 42, 255)
        };
        let border = if primary {
            Color::from_rgba8(96, 165, 250, 220)
        } else {
            Color::from_rgba8(82, 82, 91, 220)
        };
        let rr = RoundedRect::from_rect(to_kurbo_rect(rect), 6.0);
        scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
        scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &rr);

        let (tw, _) = text_engine.measure_text(label, 12.0, None);
        text_engine.draw_text(
            scene,
            label,
            PointF::new(rect.x + (rect.width - tw) * 0.5, rect.y + 6.5),
            12.0,
            ColorRgba::WHITE,
            None,
            ui_to_phys,
        );
        layout.buttons.push((kind, rect));
        fx += bw + 8.0;
    }

    layout
}

#[allow(clippy::too_many_arguments)]
fn draw_slot_section(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    layout: &mut SettingsLayout,
    ui_to_phys: Affine,
    x: f32,
    y: f32,
    width: f32,
    title: &str,
    slots: &[ShortcutSlot],
) -> f32 {
    text_engine.draw_text(
        scene,
        title,
        PointF::new(x, y),
        11.5,
        ColorRgba::new(161, 161, 170, 255),
        None,
        ui_to_phys,
    );

    let card_y = y + 20.0;
    let row_h = 36.0f32;
    let card_h = slots.len() as f32 * row_h;
    let card_rect = RoundedRect::new(
        f64::from(x),
        f64::from(card_y),
        f64::from(x + width),
        f64::from(card_y + card_h),
        8.0,
    );
    scene.fill(
        Fill::NonZero,
        ui_to_phys,
        Color::from_rgba8(39, 39, 42, 235),
        None,
        &card_rect,
    );
    scene.stroke(
        &Stroke::new(1.0),
        ui_to_phys,
        Color::from_rgba8(63, 63, 70, 220),
        None,
        &card_rect,
    );

    let pill_w = 152.0f32;
    let pill_h = 26.0f32;

    for (i, &slot) in slots.iter().enumerate() {
        let row_y = card_y + i as f32 * row_h;
        if i > 0 {
            let sep = Rect::new(
                f64::from(x + 12.0),
                f64::from(row_y),
                f64::from(x + width - 12.0),
                f64::from(row_y + 1.0),
            );
            scene.fill(
                Fill::NonZero,
                ui_to_phys,
                Color::from_rgba8(63, 63, 70, 140),
                None,
                &sep,
            );
        }

        text_engine.draw_text(
            scene,
            slot.label(),
            PointF::new(x + 14.0, row_y + 10.0),
            12.5,
            ColorRgba::new(244, 244, 245, 255),
            None,
            ui_to_phys,
        );

        let pill_rect = RectF::new(
            x + width - pill_w - 10.0,
            row_y + (row_h - pill_h) * 0.5,
            pill_w,
            pill_h,
        );
        let kind = SettingsButtonKind::SlotPill(slot);
        let is_recording = view.recording_slot == Some(slot);
        let is_hovered = view.hovered_button == Some(kind);
        let has_os_conflict = view.os_conflict_slots.contains(&slot);

        let (fill, border, label) = if is_recording {
            (
                Color::from_rgba8(37, 99, 235, 245),
                Color::from_rgba8(96, 165, 250, 255),
                i18n::t().settings_pill_recording.to_string(),
            )
        } else if has_os_conflict {
            (
                Color::from_rgba8(120, 53, 15, 220),
                Color::from_rgba8(245, 158, 11, 255),
                format!("! {}", view.shortcuts.get(slot).display_platform()),
            )
        } else {
            let f = if is_hovered {
                Color::from_rgba8(63, 63, 70, 255)
            } else {
                Color::from_rgba8(24, 24, 27, 255)
            };
            (
                f,
                Color::from_rgba8(82, 82, 91, 230),
                view.shortcuts.get(slot).display_platform(),
            )
        };

        let rr = RoundedRect::from_rect(to_kurbo_rect(pill_rect), 6.0);
        scene.fill(Fill::NonZero, ui_to_phys, fill, None, &rr);
        scene.stroke(&Stroke::new(1.0), ui_to_phys, border, None, &rr);

        let (tw, _) = text_engine.measure_text(&label, 12.0, None);
        text_engine.draw_text(
            scene,
            &label,
            PointF::new(
                pill_rect.x + (pill_rect.width - tw) * 0.5,
                pill_rect.y + 5.5,
            ),
            12.0,
            ColorRgba::WHITE,
            None,
            ui_to_phys,
        );

        layout.buttons.push((kind, pill_rect));
    }

    card_y + card_h
}
