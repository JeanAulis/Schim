//! Compact settings controls. Keep the option indices of the former dropdowns
//! so keyboard and pointer input both go through the existing config actions.
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_destination_link(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    tr: Affine,
    x: f32,
    y: f32,
    width: f32,
    section: &str,
    title: &str,
    desc: &str,
    kind: SettingsButtonKind,
) -> f32 {
    let btn_w = 78.;
    let text_w = width - 2. * CARD_PAD_X - btn_w - 16.;
    let h = measure_row_text_h(te, desc, text_w);
    let row_y = draw_section_card(scene, te, pal, tr, x, y, width, section, h);
    let title = services::fit(
        te,
        title,
        TextStyle::new(FONT_ROW_TITLE, WEIGHT_REGULAR, pal.text_primary),
        text_w,
    );
    let row = RectF::new(x, row_y, width, h);
    draw_row_text_block(
        scene,
        te,
        pal,
        tr,
        row,
        RowText {
            title: &title,
            desc,
            restart_badge: false,
            restart_pending: false,
        },
        text_w,
    );
    let btn = RectF::new(
        row.right() - CARD_PAD_X - btn_w,
        row.center().y - CONTROL_H / 2.,
        btn_w,
        CONTROL_H,
    );
    draw_compact_button(
        scene,
        te,
        pal,
        layout,
        tr,
        btn,
        kind,
        i18n::t().settings_go,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );
    row.bottom()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_annotation_defaults(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    tr: Affine,
    x: f32,
    y: f32,
    width: f32,
) -> f32 {
    let t = i18n::t();
    let top = draw_section_card(
        scene,
        te,
        pal,
        tr,
        x,
        y,
        width,
        t.sec_annotation_defaults,
        2. * ROW_H,
    );
    draw_row_sep(scene, pal, tr, x, top + ROW_H, width);
    let row_right = x + width - CARD_PAD_X;
    let control_w = 28. * COLOR_PRESETS.len() as f32;
    for (idx, (id, title, desc)) in [
        (
            DropdownId::DefaultColor,
            t.pref_default_color,
            color_name(view.values.default_color),
        ),
        (
            DropdownId::StrokeWidth,
            t.pref_stroke_width,
            stroke_width_label(view.values.stroke_width),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let row = RectF::new(x, top + idx as f32 * ROW_H, width, ROW_H);
        if view.values.navigation.target == Some(Destination::Preference(view.active_category, id))
        {
            layout.target_rect = Some(row);
        }
        draw_row_text_block(
            scene,
            te,
            pal,
            tr,
            row,
            RowText {
                title,
                desc: &desc,
                restart_badge: false,
                restart_pending: false,
            },
            width - control_w - CARD_PAD_X * 2. - 16.,
        );
        let color = id == DropdownId::DefaultColor;
        let count = if color {
            COLOR_PRESETS.len()
        } else {
            STROKE_WIDTH_PRESETS.len()
        };
        let step = control_w / count as f32;
        for i in 0..count {
            let kind = SettingsButtonKind::DropdownOption(id, i);
            let cx = row_right - control_w + (i as f32 + 0.5) * step;
            let cy = row.center().y;
            let hit = RectF::new(cx - step / 2., cy - 14., step, 28.);
            let hover = view.hovered_button == Some(kind);
            let selected = if color {
                view.values.default_color == COLOR_PRESETS[i]
            } else {
                (view.values.stroke_width - STROKE_WIDTH_PRESETS[i]).abs() < 0.05
            };
            let rr = RoundedRect::from_rect(
                to_kurbo_rect(RectF::new(hit.x + 2., cy - 12., step - 4., 24.)),
                if color { 12. } else { RADIUS_CONTROL },
            );
            if !color || hover {
                scene.fill(
                    Fill::NonZero,
                    tr,
                    if selected {
                        pal.bg_sidebar_active
                    } else if hover {
                        pal.bg_control_hover
                    } else {
                        pal.bg_control
                    },
                    None,
                    &rr,
                );
            }
            if selected || hover {
                scene.stroke(
                    &Stroke::new(if selected { 2. } else { 1. }),
                    tr,
                    if selected {
                        pal.accent_mark
                    } else {
                        pal.accent_focus_border
                    },
                    None,
                    &rr,
                );
            }
            if color {
                let dot = Circle::new((f64::from(cx), f64::from(cy)), 9.);
                scene.fill(Fill::NonZero, tr, to_peniko(COLOR_PRESETS[i]), None, &dot);
                scene.stroke(&Stroke::new(1.), tr, pal.swatch_ring, None, &dot);
            } else {
                let thick = STROKE_WIDTH_PRESETS[i];
                let line = RoundedRect::from_rect(
                    to_kurbo_rect(RectF::new(cx - 13., cy - thick / 2., 26., thick)),
                    4.,
                );
                scene.fill(
                    Fill::NonZero,
                    tr,
                    to_peniko(if selected {
                        pal.text_active
                    } else {
                        pal.text_control
                    }),
                    None,
                    &line,
                );
            }
            layout.body_action(kind, hit);
        }
    }
    top + 2. * ROW_H
}
