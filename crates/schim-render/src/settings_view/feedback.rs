//! A single modal surface owns pointer and keyboard focus. Only a repeated
//! failure needs a GPU backdrop. Regular settings and capture do not use it.
use super::*;
use crate::{BaseLayer, FilterPipelineCache};

#[derive(Clone, Copy)]
pub enum DialogView<'a> {
    Unsaved { proxy: bool, translation: bool },
    Alert(&'a str),
    Delete,
}
#[derive(Clone, Copy, Default)]
pub struct FeedbackView<'a> {
    pub dialog: Option<DialogView<'a>>,
    pub focus: usize,
    pub progress: f32,
    pub shake_x: f32,
}

pub fn draw_settings_with_feedback(
    scene: &mut Scene,
    view: &SettingsPanelView<'_>,
    te: &mut TextEngine,
    filters: Option<&FilterPipelineCache>,
    backdrop: &mut Option<BaseLayer>,
) -> SettingsLayout {
    let mut layout = draw_settings_panel(scene, view, te);
    let feedback = view.values.feedback;
    let Some(dialog) = feedback.dialog else {
        *backdrop = None;
        return layout;
    };
    let (vw, vh) = view.viewport_logical;
    let scale = view.scale_factor.max(0.1);
    let tr = Affine::scale(f64::from(scale));
    let (w, h) = ((vw * scale).round() as u32, (vh * scale).round() as u32);
    let alert = matches!(dialog, DialogView::Alert(_));
    if !alert
        || backdrop
            .as_ref()
            .is_some_and(|b| b.width() != w || b.height() != h || b.scale_factor() != scale)
    {
        *backdrop = None;
    }
    if alert
        && backdrop.is_none()
        && let Some(filters) = filters
    {
        match filters.blur_backdrop(scene, w, h, scale) {
            Ok(base) => *backdrop = Some(base),
            Err(_) => tracing::warn!("settings backdrop unavailable"),
        }
    }
    if backdrop.is_some() {
        scene.reset();
    }
    let pal = Palette::resolve(view.dark);
    let t = i18n::t();
    let (title, detail, buttons): (&str, String, &[&str]) = match dialog {
        DialogView::Unsaved { proxy, translation } => {
            let text = if proxy && translation {
                t.form_unsaved_both.to_owned()
            } else {
                i18n::fill(
                    t.form_unsaved_detail,
                    &[&if proxy { t.proxy_title } else { t.tr_title }],
                )
            };
            (
                t.form_unsaved_title,
                text,
                &[t.form_cancel, t.form_revert, t.form_save],
            )
        }
        DialogView::Delete => (
            t.tr_delete_title,
            t.tr_delete_detail.into(),
            &[t.form_cancel, t.form_remove],
        ),
        DialogView::Alert(message) => (
            t.form_alert_title,
            message.to_owned(),
            &[t.form_alert_close],
        ),
    };
    let progress = feedback.progress.clamp(0., 1.);
    layout.buttons.clear();
    layout.body_actions.clear();
    layout.dropdown_items.clear();
    layout.dropdown_menu_rect = None;
    layout.field_positions.clear();
    scene.fill(
        Fill::NonZero,
        tr,
        Color::from_rgba8(0, 0, 0, if alert { (progress * 88.) as u8 } else { 100 }),
        None,
        &Rect::new(0., 0., f64::from(vw), f64::from(vh)),
    );
    let width = 410_f32.min(vw - 36.);
    let text_width = width - 44.;
    let heading = TextStyle::new(16., WEIGHT_MEDIUM, pal.text_heading);
    let body = TextStyle::new(FONT_ROW_TITLE, WEIGHT_REGULAR, pal.text_primary);
    let text_height = te
        .measure_styled_text(&detail, body, Some(text_width))
        .1
        .min(vh - 152.);
    let height = 120. + text_height;
    let x = (vw - width) * 0.5;
    let center = (vh - height) * 0.5;
    let y = if alert {
        center + (vh - FOOTER_H * 0.5 - center) * (1. - progress)
    } else {
        center
    };
    let panel = RectF::new(x, y, width, height);
    let rr = RoundedRect::from_rect(to_kurbo_rect(panel), 12.);
    for inset in [9., 6., 3.] {
        let shade = RectF::new(
            x - inset,
            y - inset + 4.,
            width + inset * 2.,
            height + inset * 2.,
        );
        scene.fill(
            Fill::NonZero,
            tr,
            Color::from_rgba8(0, 0, 0, 12),
            None,
            &RoundedRect::from_rect(to_kurbo_rect(shade), 16.),
        );
    }
    scene.fill(Fill::NonZero, tr, pal.bg_card, None, &rr);
    scene.stroke(&Stroke::new(1.), tr, pal.border_control, None, &rr);
    te.draw_styled_text(
        scene,
        title,
        PointF::new(x + 22., y + 20.),
        heading,
        None,
        tr,
    );
    scene.push_clip_layer(
        Fill::NonZero,
        tr,
        &to_kurbo_rect(RectF::new(x + 22., y + 51., text_width, text_height + 2.)),
    );
    te.draw_styled_text(
        scene,
        &detail,
        PointF::new(x + 22., y + 51.),
        body,
        Some(text_width),
        tr,
    );
    scene.pop_layer();
    let actions = if matches!(dialog, DialogView::Delete) {
        pal.destructive()
    } else {
        pal
    };
    let mut right = x + width - 21.;
    for (i, label) in buttons.iter().enumerate().rev() {
        let bw = (te.measure_text(label, FONT_CONTROL, None).0 + 26.).max(76.);
        right -= bw;
        let rect = RectF::new(
            right,
            panel.bottom() - PRIMARY_BTN_H - 18.,
            bw,
            PRIMARY_BTN_H,
        );
        if feedback.focus == i {
            let ring = RectF::new(rect.x - 3., rect.y - 3., rect.width + 6., rect.height + 6.);
            scene.stroke(
                &Stroke::new(1.8),
                tr,
                pal.accent_focus_border,
                None,
                &RoundedRect::from_rect(to_kurbo_rect(ring), RADIUS_CONTROL + 3.),
            );
        }
        draw_compact_button(
            scene,
            te,
            &actions,
            &mut layout,
            tr,
            rect,
            SettingsButtonKind::DialogAction(i),
            label,
            i + 1 == buttons.len(),
            view.hovered_button,
            None,
        );
        right -= 10.;
    }
    layout
}
