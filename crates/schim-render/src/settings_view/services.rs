//! Shared settings rows for translation and proxy configuration.
use super::*;
use schim_core::network::ProxyMode;

pub const PROTOCOLS: [&str; 4] = ["HTTP", "HTTPS", "SOCKS5", "SOCKS5H"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceField {
    Host,
    Port,
    Username,
    Password,
    Bypass,
    Region,
    Url,
    Model,
    Key,
}

#[derive(Default)]
pub struct ServiceView<'a> {
    pub proxy_mode: ProxyMode,
    pub protocol: usize,
    pub engine: usize,
    pub target: usize,
    pub host: &'a str,
    pub port: &'a str,
    pub username: &'a str,
    pub bypass: &'a str,
    pub region: &'a str,
    pub url: &'a str,
    pub model: &'a str,
    // The renderer never receives a password or key.
    pub secret_len: usize,
    pub focus: Option<ServiceField>,
    pub cursor: usize,
    pub select_all: bool,
    pub testing: bool,
    pub confirming: bool,
    pub dirty: bool,
    pub result: Option<(&'a str, bool)>,
}

enum Row<'a> {
    Choice(DropdownId, &'a str, &'a str),
    Input(ServiceField, &'a str, &'a str, &'a str),
}

fn field(
    scene: &mut Scene,
    te: &mut TextEngine,
    pal: &Palette,
    tr: Affine,
    layout: &mut SettingsLayout,
    view: &SettingsPanelView<'_>,
    row: RectF,
    id: ServiceField,
    title: &str,
    value: &str,
    hint: &str,
) {
    let v = &view.values.service;
    let kind = SettingsButtonKind::EditField(id);
    let focused = v.focus == Some(id);
    let label = TextStyle::new(FONT_ROW_TITLE, WEIGHT_REGULAR, pal.text_primary);
    let h = te.measure_styled_text(title, label, None).1;
    te.draw_styled_text(
        scene,
        title,
        PointF::new(row.x + CARD_PAD_X, row.y + (row.height - h) * 0.5),
        label,
        None,
        tr,
    );
    let w = (row.width * 0.59).min(370.);
    let input = RectF::new(
        row.right() - CARD_PAD_X - w,
        row.y + (row.height - CONTROL_H) * 0.5,
        w,
        CONTROL_H,
    );
    let rr = RoundedRect::from_rect(to_kurbo_rect(input), RADIUS_CONTROL);
    let hover = view.hovered_button == Some(kind);
    scene.fill(
        Fill::NonZero,
        tr,
        if focused {
            pal.bg_log_well
        } else if hover {
            pal.bg_control_hover
        } else {
            pal.bg_control
        },
        None,
        &rr,
    );
    scene.stroke(
        &Stroke::new(if focused { 1.5 } else { 1. }),
        tr,
        if focused {
            pal.accent_focus_border
        } else {
            pal.border_control
        },
        None,
        &rr,
    );
    let style = TextStyle::new(
        FONT_CONTROL,
        WEIGHT_REGULAR,
        if value.is_empty() {
            pal.text_muted
        } else {
            pal.text_control
        },
    );
    let text = if value.is_empty() { hint } else { value };
    let shaped = te.build_styled_layout(text, style, None);
    let (tw, th) = (shaped.full_width(), shaped.height());
    let prefix = &value[..value
        .char_indices()
        .nth(v.cursor)
        .map_or(value.len(), |(i, _)| i)];
    let cw = if focused && !prefix.is_empty() {
        te.measure_styled_text(prefix, style, None).0
    } else {
        0.
    };
    let left = input.x + 8.;
    let avail = w - 16.;
    let x = left - (cw - avail + 1.).max(0.);
    let y = input.y + (CONTROL_H - th) * 0.5;
    scene.push_clip_layer(
        Fill::NonZero,
        tr,
        &to_kurbo_rect(RectF::new(left - 1., input.y, avail + 2., input.height)),
    );
    if focused && v.select_all && !value.is_empty() {
        scene.fill(
            Fill::NonZero,
            tr,
            pal.accent_recording_bg,
            None,
            &to_kurbo_rect(RectF::new(x, y, tw, th)),
        );
    }
    TextEngine::paint(scene, &shaped, PointF::new(x, y), tr);
    let mut positions = vec![(x, 0)];
    if !value.is_empty() {
        let mut px = x;
        let mut count = 0;
        for cluster in shaped
            .lines()
            .flat_map(|line| line.runs())
            .flat_map(|run| run.clusters())
        {
            count += value[cluster.text_range()].chars().count();
            px += cluster.advance();
            positions.push((px, count));
        }
    }
    layout.field_positions.push((id, input, positions));
    if focused && !v.select_all {
        scene.fill(
            Fill::NonZero,
            tr,
            pal.accent_mark,
            None,
            &to_kurbo_rect(RectF::new(x + cw, input.y + 5., 1.25, 16.)),
        );
    }
    scene.pop_layer();
    if let Some(hit) = clip_rect_to_bounds(input, layout.body_rect) {
        layout.buttons.push((kind, hit));
    }
}

pub(super) fn draw(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    triggers: &mut Vec<(DropdownId, RectF)>,
    tr: Affine,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
    use Row::*;
    use ServiceField::*;
    use SettingsButtonKind::*;
    let t = i18n::t();
    let v = &view.values.service;
    let proxy = view.active_category == SettingsCategory::Proxy;
    let mask = "•".repeat(v.secret_len);
    let mut rows = Vec::new();
    let note = if proxy {
        rows.push(Choice(DropdownId::NetworkProxy, t.proxy_mode, ""));
        match v.proxy_mode {
            ProxyMode::System => t.proxy_env,
            ProxyMode::Direct => t.proxy_no,
            ProxyMode::Custom => {
                rows.extend([
                    Choice(DropdownId::ProxyProtocol, t.proxy_protocol, ""),
                    Input(Host, t.proxy_host, v.host, "127.0.0.1"),
                    Input(Port, t.proxy_port, v.port, "7890"),
                    Input(Username, t.proxy_username, v.username, t.proxy_optional),
                    Input(Password, t.proxy_password, &mask, t.form_keep),
                    Input(
                        Bypass,
                        t.proxy_bypass,
                        v.bypass,
                        "localhost, 127.0.0.1, .example.org",
                    ),
                ]);
                t.proxy_note
            }
        }
    } else {
        rows.extend([
            Choice(DropdownId::TranslationEngine, t.tr_engine, ""),
            Choice(DropdownId::TranslationTarget, t.tr_target, ""),
        ]);
        if v.engine == 1 {
            rows.push(Input(Region, t.tr_region, v.region, "eastasia"));
        }
        if v.engine == 2 {
            rows.push(Input(
                Url,
                t.tr_base_url,
                v.url,
                "https://api.openai.com/v1",
            ));
            rows.push(Input(Model, t.tr_model, v.model, "gpt-4o-mini"));
        }
        if v.engine != 0 {
            rows.push(Input(Key, t.tr_key, &mask, t.form_keep));
            t.tr_privacy
        } else if cfg!(windows) {
            t.tr_windows_hint
        } else {
            t.tr_local_hint
        }
    };
    let row_h = if proxy { 42. } else { ROW_H };
    y = draw_section_card(
        scene,
        te,
        pal,
        tr,
        x,
        y,
        w,
        if proxy { t.proxy_server } else { t.tr_service },
        rows.len() as f32 * row_h,
    );
    for (i, item) in rows.into_iter().enumerate() {
        if i > 0 {
            draw_row_sep(scene, pal, tr, x, y, w)
        }
        let row = RectF::new(x, y, w, row_h);
        match item {
            Choice(id, title, desc) => {
                let options = build_dropdown_options(id, &view.values);
                let label = options.iter().find(|o| o.selected).unwrap_or(&options[0]);
                draw_dropdown_row(
                    scene,
                    te,
                    view,
                    pal,
                    layout,
                    triggers,
                    tr,
                    row,
                    184.,
                    RowText {
                        title,
                        desc,
                        restart_badge: false,
                        restart_pending: false,
                    },
                    id,
                    &label.label,
                    None,
                );
            }
            Input(id, title, text, hint) => {
                field(scene, te, pal, tr, layout, view, row, id, title, text, hint)
            }
        }
        y += row_h;
    }
    y += 10.;
    let note_style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, pal.text_muted);
    for line in [
        note,
        if proxy || v.engine == 0 {
            ""
        } else {
            t.tr_example
        },
    ] {
        if line.is_empty() {
            continue;
        }
        te.draw_styled_text(
            scene,
            line,
            PointF::new(x + 2., y),
            note_style,
            Some(w - 4.),
            tr,
        );
        y += te.measure_styled_text(line, note_style, Some(w - 4.)).1 + 3.;
    }
    y += 10.;
    let mut left = x;
    for (action, label, visible) in [
        (
            TestService,
            if v.testing {
                t.form_testing
            } else if proxy {
                t.proxy_test
            } else {
                t.tr_sample
            },
            true,
        ),
        (
            ClearCredential,
            if v.confirming {
                t.form_confirm
            } else {
                t.form_clear
            },
            if proxy {
                v.proxy_mode == ProxyMode::Custom && !v.username.is_empty()
            } else {
                v.engine != 0
            },
        ),
    ] {
        if !visible {
            continue;
        }
        let width = (te.measure_text(label, FONT_CONTROL, None).0 + 24.).max(66.);
        let bx = left;
        left += width + 8.;
        draw_compact_button(
            scene,
            te,
            pal,
            layout,
            tr,
            RectF::new(bx, y, width, PRIMARY_BTN_H),
            action,
            label,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
    }
    y += PRIMARY_BTN_H;
    if let Some((message, false)) = v.result {
        let style = TextStyle::new(FONT_CONTROL, WEIGHT_MEDIUM, pal.text_primary);
        y += 10.;
        te.draw_styled_text(
            scene,
            message,
            PointF::new(x + 2., y),
            style,
            Some(w - 4.),
            tr,
        );
        y += te.measure_styled_text(message, style, Some(w - 4.)).1;
    }
    y
}
