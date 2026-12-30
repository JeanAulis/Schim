//! Shared settings rows for translation and proxy configuration.
use super::*;
use schim_core::{
    network::ProxyMode,
    translation::{Directory as ModelDirectory, PROVIDERS},
};
pub const MODEL_PAGE: usize = 6;
pub struct ServiceSummary<'a> {
    pub id: u64,
    pub name: &'a str,
    pub engine: usize,
    pub model: &'a str,
    pub target: usize,
    pub proxy: Option<ProxyMode>,
    pub active: bool,
    pub loopback: bool,
}

pub const PROTOCOLS: [&str; 4] = ["HTTP", "HTTPS", "SOCKS5", "SOCKS5H"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceField {
    Name,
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
    pub username: String,
    pub name: &'a str,
    pub inherit: bool,
    pub loopback: bool,
    pub creating: bool,
    pub editing_id: u64,
    pub global_mode: ProxyMode,
    pub models: &'a [String],
    pub model_start: usize,
    pub querying: bool,
    pub confirming_proxy: bool,
    pub saved_proxy: bool,
    pub saved_key: bool,
    pub proxy_dirty: bool,
    pub translation_dirty: bool,
    pub services: Vec<ServiceSummary<'a>>,
    pub bypass: &'a str,
    pub region: &'a str,
    pub url: &'a str,
    pub model: &'a str,
    // The renderer never receives a password or key.
    pub key_mask: String,
    pub password_mask: String,
    pub focus: Option<ServiceField>,
    pub preedit: &'a str,
    pub invalid: Option<ServiceField>,
    pub cursor: usize,
    pub select_all: bool,
    pub testing: bool,
    pub checked: bool,
    pub confirming: bool,
    pub dirty: bool,
    pub result: Option<(&'a str, bool)>,
}

enum Row<'a> {
    Directory,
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
    let invalid = v.invalid == Some(id);
    if view.values.navigation.target == Some(Destination::Field(view.active_category, id)) {
        layout.target_rect = Some(row);
    }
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
        &Stroke::new(if invalid || focused { 1.5 } else { 1. }),
        tr,
        if invalid {
            to_peniko(pal.text_status_err)
        } else if focused {
            pal.accent_focus_border
        } else {
            pal.border_control
        },
        None,
        &rr,
    );
    let composing = focused && id == ServiceField::Name && !v.preedit.is_empty();
    let mut cursor = v.cursor;
    let composed;
    let value = if composing {
        let selected = if v.select_all { "" } else { value };
        let mut prefix: String = selected.chars().take(v.cursor).collect();
        prefix.push_str(v.preedit);
        cursor = prefix.chars().count();
        prefix.extend(selected.chars().skip(v.cursor));
        composed = prefix;
        composed.as_str()
    } else {
        value
    };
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
        .nth(cursor)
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
    if focused && !composing && v.select_all && !value.is_empty() {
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
    if focused && id == ServiceField::Name {
        layout.ime_caret = Some(RectF::new(x + cw, input.y + 5., 1.25, 16.));
        if composing {
            let width = te.measure_styled_text(v.preedit, style, None).0;
            scene.fill(
                Fill::NonZero,
                tr,
                pal.accent_mark,
                None,
                &to_kurbo_rect(RectF::new(
                    x + cw - width,
                    input.y + CONTROL_H - 4.,
                    width,
                    1.,
                )),
            );
        }
    }
    if focused && (!v.select_all || composing) {
        scene.fill(
            Fill::NonZero,
            tr,
            pal.accent_mark,
            None,
            &to_kurbo_rect(RectF::new(x + cw, input.y + 5., 1.25, 16.)),
        );
    }
    scene.pop_layer();
    layout.body_action(kind, input);
}

#[allow(clippy::too_many_arguments)]
fn service_list(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    tr: Affine,
    x: f32,
    mut y: f32,
    w: f32,
) -> f32 {
    use SettingsButtonKind::*;
    let v = &view.values.service;
    let t = i18n::t();
    let style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, pal.text_muted);
    let bw = (te.measure_text(t.form_add, FONT_CONTROL, None).0 + 24.).max(96.);
    draw_section_heading(scene, te, pal, tr, x, y + 5., t.tr_list);
    draw_compact_button(
        scene,
        te,
        pal,
        layout,
        tr,
        RectF::new(x + w - bw, y, bw, CONTROL_H),
        AddService,
        t.form_add,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );
    y += CONTROL_H + 8.;
    if !v.services.is_empty() {
        let height = 58.;
        y = draw_section_card(
            scene,
            te,
            pal,
            tr,
            x,
            y - SECTION_HEADER_H,
            w,
            "",
            height * v.services.len() as f32,
        );
        for (index, c) in v.services.iter().enumerate() {
            if index > 0 {
                draw_row_sep(scene, pal, tr, x, y, w);
            }
            let mut right = x + w - CARD_PAD_X;
            for (action, label, visible) in [
                (
                    DeleteService(c.id),
                    t.form_remove,
                    c.engine != 0 || !c.active,
                ),
                (EditService(c.id), t.form_edit, true),
                (
                    ActivateService(c.id),
                    t.form_use,
                    !c.active && !(cfg!(windows) && c.engine == 0),
                ),
            ] {
                if !visible {
                    continue;
                }
                let bw = (te.measure_text(label, FONT_CONTROL, None).0 + 20.).max(48.);
                right -= bw;
                draw_compact_button(
                    scene,
                    te,
                    pal,
                    layout,
                    tr,
                    RectF::new(right, y + (height - CONTROL_H) * 0.5, bw, CONTROL_H),
                    action,
                    label,
                    false,
                    view.hovered_button,
                    Some(layout.body_rect),
                );
                right -= 6.;
            }
            let p = PROVIDERS[c.engine].label();
            let name = if c.name.is_empty() { p } else { c.name };
            let unavailable = cfg!(windows) && c.engine == 0;
            let label = if unavailable && c.active {
                format!("{}  ·  {name}", t.form_unavailable)
            } else if c.active {
                format!("{}  ·  {name}", t.form_active)
            } else if !v.creating && c.id == v.editing_id {
                format!("{}  ·  {name}", t.form_editing)
            } else {
                name.to_string()
            };
            let target = languages(t).get(c.target).copied().unwrap_or(t.tr_lang_zh);
            let detail = if c.model.is_empty() { target } else { c.model };
            let policy = if unavailable {
                t.form_unavailable.into()
            } else if c.engine == 0 {
                t.form_on_device.into()
            } else if c.loopback {
                t.form_loopback.into()
            } else if let Some(mode) = c.proxy {
                format!("{} · {}", t.form_override, proxy_label(mode))
            } else {
                i18n::fill(t.form_global, &[&proxy_label(v.global_mode)])
            };
            let desc = if p == name {
                detail.to_string()
            } else {
                format!("{p}  ·  {detail}")
            };
            let w = right - x - CARD_PAD_X - 6.;
            let title = TextStyle::new(
                FONT_ROW_TITLE,
                WEIGHT_MEDIUM,
                if unavailable {
                    pal.text_muted
                } else if c.active {
                    pal.text_success
                } else {
                    pal.text_primary
                },
            );
            let route = fit(te, &policy, style, w * 0.60);
            let route_w = te.measure_styled_text(&route, style, None).0;
            let description = fit(te, &desc, style, w - route_w - 15.);
            let detail = format!("{route}  ·  {description}");
            for (s, style, dy) in [(&label, title, 10.), (&detail, style, 30.)] {
                let line = fit(te, s, style, w);
                te.draw_styled_text(
                    scene,
                    &line,
                    PointF::new(x + CARD_PAD_X, y + dy),
                    style,
                    None,
                    tr,
                );
            }
            y += height;
        }
    }
    y + SECTION_GAP
}

#[allow(clippy::too_many_arguments)]
fn proxy_summary(
    scene: &mut Scene,
    te: &mut TextEngine,
    view: &SettingsPanelView<'_>,
    pal: &Palette,
    layout: &mut SettingsLayout,
    tr: Affine,
    x: f32,
    y: f32,
    w: f32,
) -> f32 {
    let t = i18n::t();
    let label = format!(
        "{}  ·  {}",
        t.form_active,
        proxy_label(view.values.service.global_mode)
    );
    let title = TextStyle::new(13., WEIGHT_SEMIBOLD, pal.text_primary);
    let style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, pal.text_muted);
    let bw = te.measure_text(t.form_proxy_link, FONT_CONTROL, None).0 + 22.;
    let desc_w = w - bw - 3. * CARD_PAD_X;
    let th = te.measure_styled_text(&label, title, None).1;
    let h = th
        + te.measure_styled_text(t.form_proxy_scope, style, Some(desc_w))
            .1
        + 24.;
    let area = RectF::new(x, y, w, h);
    let rr = RoundedRect::from_rect(to_kurbo_rect(area), RADIUS_CARD);
    scene.fill(Fill::NonZero, tr, pal.bg_card, None, &rr);
    scene.stroke(&Stroke::new(1.), tr, pal.border_card, None, &rr);
    draw_icon(
        scene,
        Icon::Check,
        PointF::new(x + CARD_PAD_X + 7., y + 10. + th / 2.),
        15.,
        to_peniko(pal.text_success),
        tr,
    );
    te.draw_styled_text(
        scene,
        &label,
        PointF::new(x + CARD_PAD_X + 20., y + 10.),
        title,
        None,
        tr,
    );
    te.draw_styled_text(
        scene,
        t.form_proxy_scope,
        PointF::new(x + CARD_PAD_X, y + 14. + th),
        style,
        Some(desc_w),
        tr,
    );
    draw_compact_button(
        scene,
        te,
        pal,
        layout,
        tr,
        RectF::new(
            area.right() - CARD_PAD_X - bw,
            area.center().y - CONTROL_H / 2.,
            bw,
            CONTROL_H,
        ),
        SettingsButtonKind::ViewServices,
        t.form_proxy_link,
        false,
        view.hovered_button,
        Some(layout.body_rect),
    );
    area.bottom() + SECTION_GAP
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
    let provider = &PROVIDERS[v.engine];
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    let heading;
    if proxy {
        y = proxy_summary(scene, te, view, pal, layout, tr, x, y, w);
        heading = t.proxy_server.to_owned();
        notes.push(t.form_proxy_test_host);
        rows.push(Choice(DropdownId::NetworkProxy, t.proxy_mode, ""));
        notes.push(match v.proxy_mode {
            ProxyMode::System => t.proxy_env,
            ProxyMode::Direct => t.proxy_no,
            ProxyMode::Custom => t.proxy_note,
        });
    } else {
        y = service_list(scene, te, view, pal, layout, tr, x, y, w);
        let name = if v.name.is_empty() {
            provider.label()
        } else {
            v.name
        };
        heading = if v.creating {
            t.form_new.to_owned()
        } else {
            format!("{}  ·  {name}", t.form_editing)
        };
        rows.extend([
            Input(Name, t.form_name, v.name, provider.label()),
            Choice(DropdownId::TranslationEngine, t.tr_engine, ""),
            Choice(DropdownId::TranslationTarget, t.tr_target, ""),
        ]);
        if v.engine == 1 {
            rows.push(Input(Region, t.tr_region, v.region, "eastasia"));
        }
        if v.engine >= 2 {
            rows.push(Input(
                Url,
                t.tr_base_url,
                v.url,
                "https://api.example.com/v1",
            ));
            rows.push(Input(
                Model,
                t.tr_model,
                v.model,
                if provider.directory == ModelDirectory::Manual {
                    t.tr_model_manual
                } else {
                    t.tr_model_hint
                },
            ));
        }
        if v.engine != 0 {
            rows.push(Input(
                Key,
                t.tr_key,
                &v.key_mask,
                if v.saved_key {
                    t.form_secured
                } else if v.engine == 2 {
                    t.form_local_key
                } else {
                    t.form_key_prompt
                },
            ));
            if provider.directory != ModelDirectory::Manual {
                rows.push(Directory);
            }
            rows.push(Choice(DropdownId::ServiceProxy, t.tr_proxy, ""));
            if v.loopback {
                notes.push(t.form_loopback_info);
            }
            notes.extend([t.tr_privacy, t.tr_example]);
        } else {
            notes.push(if cfg!(windows) {
                t.tr_windows_hint
            } else {
                t.tr_local_hint
            });
        }
    }
    let custom = (proxy || (v.engine != 0 && !v.inherit)) && v.proxy_mode == ProxyMode::Custom;
    if custom {
        rows.extend([
            Choice(DropdownId::ProxyProtocol, t.proxy_protocol, ""),
            Input(Host, t.proxy_host, v.host, "127.0.0.1"),
            Input(Port, t.proxy_port, v.port, "7890"),
            Input(
                Username,
                t.proxy_username,
                &v.username,
                if v.saved_proxy {
                    t.form_secured
                } else {
                    t.proxy_optional
                },
            ),
            Input(
                Password,
                t.proxy_password,
                &v.password_mask,
                if v.saved_proxy {
                    t.form_secured
                } else {
                    t.proxy_optional
                },
            ),
            Input(
                Bypass,
                t.proxy_bypass,
                v.bypass,
                "localhost, 127.0.0.1, .example.org",
            ),
        ]);
    }
    let row_h = ROW_H;
    let heading = fit(
        te,
        &heading,
        TextStyle::new(FONT_SECTION, WEIGHT_MEDIUM, pal.text_section),
        w - 14.,
    );
    let err_style = TextStyle::new(FONT_ROW_DESC, WEIGHT_MEDIUM, pal.text_status_err);
    let issue = if let Some(field) = v.invalid
        && let Some((error, true)) = v.result
        && rows
            .iter()
            .any(|item| matches!(item,Input(id,..) if *id==field))
    {
        Some((
            field,
            error,
            te.measure_styled_text(error, err_style, Some(w - CARD_PAD_X * 2.))
                .1
                + 7.,
        ))
    } else {
        None
    };
    y = draw_section_card(
        scene,
        te,
        pal,
        tr,
        x,
        y,
        w,
        &heading,
        rows.len() as f32 * row_h + issue.map_or(0., |e| e.2),
    );
    // Optional service fields might be hidden for this provider. Searching
    // for one never changes the engine, route or draft in order to show it.
    if matches!(
        view.values.navigation.target,
        Some(
            Destination::Field(..)
                | Destination::Preference(
                    _,
                    DropdownId::ServiceProxy | DropdownId::TranslationModel
                )
        )
    ) {
        layout.target_rect = Some(RectF::new(x, y, w, row_h));
    }
    for (i, item) in rows.into_iter().enumerate() {
        if i > 0 {
            draw_row_sep(scene, pal, tr, x, y, w);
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
                    if id == DropdownId::NetworkProxy {
                        234.
                    } else {
                        206.
                    },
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
                field(scene, te, pal, tr, layout, view, row, id, title, text, hint);
                if let Some((_, message, extra)) = issue.filter(|(f, ..)| *f == id) {
                    te.draw_styled_text(
                        scene,
                        message,
                        PointF::new(x + CARD_PAD_X, row.bottom() - 3.),
                        err_style,
                        Some(w - CARD_PAD_X * 2.),
                        tr,
                    );
                    y += extra;
                }
            }
            Directory => {
                let label = if v.querying {
                    t.tr_querying
                } else if v.models.is_empty() {
                    t.tr_query
                } else {
                    t.tr_refresh_models
                };
                let bw = (te.measure_text(label, FONT_CONTROL, None).0 + 26.).max(74.);
                let bw = if v.models.is_empty() {
                    bw.max(110.)
                } else {
                    bw
                };
                draw_compact_button(
                    scene,
                    te,
                    pal,
                    layout,
                    tr,
                    RectF::new(
                        row.right() - CARD_PAD_X - bw,
                        y + (row.height - CONTROL_H) * 0.5,
                        bw,
                        CONTROL_H,
                    ),
                    FetchModels,
                    label,
                    false,
                    view.hovered_button,
                    Some(layout.body_rect),
                );
                let text = RowText {
                    title: t.tr_pick,
                    desc: "",
                    restart_badge: false,
                    restart_pending: false,
                };
                if v.models.is_empty() {
                    draw_row_text_block(scene, te, pal, tr, row, text, w - bw - 40.);
                } else {
                    let label = format!("{} · {}", t.tr_pick, v.models.len());
                    draw_dropdown_row(
                        scene,
                        te,
                        view,
                        pal,
                        layout,
                        triggers,
                        tr,
                        RectF::new(x, y, w - bw - 8., row_h),
                        164.,
                        text,
                        DropdownId::TranslationModel,
                        &label,
                        None,
                    );
                }
            }
        }
        y += row_h;
    }
    y += 12.;
    let mut left = x;
    for (action, label, visible) in [
        (
            TestService,
            if v.testing && v.dirty {
                t.form_testing_draft
            } else if v.testing {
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
            !proxy && v.engine != 0 && (v.saved_key || !v.key_mask.is_empty()),
        ),
        (
            ClearProxyCredential,
            if v.confirming_proxy {
                t.form_confirm
            } else {
                t.form_clear_proxy
            },
            custom && (v.saved_proxy || !v.username.is_empty() || !v.password_mask.is_empty()),
        ),
    ] {
        if !visible {
            continue;
        }
        let width = (te.measure_text(label, FONT_CONTROL, None).0 + 24.).max(66.);
        if left + width > x + w {
            y += PRIMARY_BTN_H + 6.;
            left = x;
        }
        draw_compact_button(
            scene,
            te,
            pal,
            layout,
            tr,
            RectF::new(left, y, width, PRIMARY_BTN_H),
            action,
            label,
            false,
            view.hovered_button,
            Some(layout.body_rect),
        );
        left += width + 8.;
    }
    y += PRIMARY_BTN_H + 10.;
    if let Some((message, error)) = v.result {
        let style = TextStyle::new(
            FONT_CONTROL,
            WEIGHT_MEDIUM,
            if error {
                pal.text_status_err
            } else {
                pal.text_primary
            },
        );
        let draft = (v.checked && v.dirty).then(|| {
            if proxy {
                i18n::fill(t.form_proxy_draft, &[&proxy_label(v.global_mode)])
            } else {
                t.form_translation_draft.to_owned()
            }
        });
        let detail = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, pal.text_primary);
        let first_h = te.measure_styled_text(message, style, Some(w - 28.)).1;
        let message_h = first_h
            + draft.as_ref().map_or(0., |text| {
                te.measure_styled_text(text, detail, Some(w - 28.)).1 + 4.
            });
        let panel = RoundedRect::from_rect(
            to_kurbo_rect(RectF::new(x, y, w, message_h + 18.)),
            RADIUS_CONTROL,
        );
        let tint = if error {
            Color::from_rgba8(235, 77, 69, 24)
        } else {
            pal.bg_card
        };
        scene.fill(Fill::NonZero, tr, tint, None, &panel);
        scene.stroke(&Stroke::new(1.), tr, pal.border_card, None, &panel);
        let marker = if error {
            to_peniko(pal.text_status_err)
        } else {
            to_peniko(pal.text_success)
        };
        scene.fill(
            Fill::NonZero,
            tr,
            marker,
            None,
            &RoundedRect::from_rect(
                to_kurbo_rect(RectF::new(x + 5., y + 6., 3., message_h + 6.)),
                1.5,
            ),
        );
        te.draw_styled_text(
            scene,
            message,
            PointF::new(x + 15., y + 9.),
            style,
            Some(w - 28.),
            tr,
        );
        if let Some(label) = draft {
            te.draw_styled_text(
                scene,
                &label,
                PointF::new(x + 15., y + 13. + first_h),
                detail,
                Some(w - 28.),
                tr,
            );
        }
        y += message_h + 28.;
    }
    let style = TextStyle::new(FONT_ROW_DESC, WEIGHT_REGULAR, pal.text_muted);
    for line in notes {
        te.draw_styled_text(scene, line, PointF::new(x + 2., y), style, Some(w - 4.), tr);
        y += te.measure_styled_text(line, style, Some(w - 4.)).1 + 3.;
    }

    y
}

/// Keep an untrusted directory entry or a long custom name on one line.
pub(super) fn fit(te: &mut TextEngine, s: &str, style: TextStyle, w: f32) -> String {
    if te.measure_styled_text(s, style, None).0 <= w {
        return s.to_owned();
    }
    let stops = s.char_indices().map(|(i, _)| i).collect::<Vec<_>>();
    let keep = stops.partition_point(|&end| {
        te.measure_styled_text(&format!("{}…", &s[..end]), style, None)
            .0
            <= w
    });
    format!(
        "{}…",
        &s[..stops.get(keep.saturating_sub(1)).copied().unwrap_or(0)]
    )
}
