//! Always exercise hit testing. Rendering to files is opt-in so a headless
//! runner does not require a GPU or create screenshots.
use super::*;
use schim_core::network::ProxyMode;

fn service(models: &[String]) -> ServiceView<'_> {
    ServiceView {
        engine: 2,
        name: "Local",
        editing_id: 2,
        url: "http://127.0.0.1:8080/v1",
        model: "fixture/chat-H",
        models,
        model_start: MODEL_PAGE,
        inherit: true,
        loopback: true,
        global_mode: ProxyMode::Direct,
        proxy_mode: ProxyMode::System,
        proxy_dirty: true,
        translation_dirty: true,
        dirty: true,
        services: vec![
            ServiceSummary {
                id: 2,
                name: "Local",
                engine: 2,
                model: "fixture/chat-A",
                target: 0,
                proxy: None,
                active: true,
                loopback: true,
            },
            ServiceSummary {
                id: 3,
                name: "Writing",
                engine: 3,
                model: "fixture/cloud",
                target: 1,
                proxy: Some(ProxyMode::System),
                active: false,
                loopback: false,
            },
        ],
        ..Default::default()
    }
}

#[test]
fn service_dialog_blocks_background_and_restores_hit_testing() {
    use SettingsButtonKind::*;
    let mut scene = Scene::new();
    let mut te = TextEngine::new();
    let shortcuts = ShortcutConfig::default();
    let models: Vec<_> = ('A'..='L').map(|c| format!("fixture/chat-{c}")).collect();
    let dir = std::env::var_os("SCHIM_PREVIEW_DIR").map(std::path::PathBuf::from);
    let gpu = dir.as_ref().map(|_| crate::GpuContext::global().unwrap());
    let filters = gpu
        .as_ref()
        .map(|g| crate::FilterPipelineCache::new(g.clone()));
    let mut backdrop = None;
    for locale in i18n::Locale::ALL {
        let _locale = crate::test_locale(locale);
        let t = locale.strings();
        let error = format!("{} (HTTP 407)", t.proxy_auth_failed);
        for dark in [false, true] {
            for (width, height, scale) in [(680., 480., 2.), (820., 584., 1.)] {
                let mut view = service_panel(&shortcuts);
                view.viewport_logical = (width, height);
                view.scale_factor = scale;
                view.dark = dark;
                view.active_category = SettingsCategory::Proxy;
                view.values.service = service(&models);
                let mut render = |view: &SettingsPanelView<'_>, name: &str| {
                    let layout = draw_settings_with_feedback(
                        &mut scene,
                        view,
                        &mut te,
                        filters.as_ref(),
                        &mut backdrop,
                    );
                    let alert = matches!(view.values.feedback.dialog, Some(DialogView::Alert(_)));
                    assert_eq!(backdrop.is_some(), alert && gpu.is_some());
                    if !name.is_empty()
                        && let (Some(dir), Some(gpu)) = (&dir, &gpu)
                    {
                        let theme = if dark { "dark" } else { "light" };
                        let path = dir.join(format!("{locale:?}-{theme}-{width}-{name}.png"));
                        let (w, h) = ((width * scale) as u32, (height * scale) as u32);
                        let tex = gpu
                            .render_scene_to_texture(
                                &scene,
                                w,
                                h,
                                backdrop.as_ref().map(crate::BaseLayer::full_draw),
                            )
                            .unwrap();
                        let rgba = crate::readback_rgba_texture(gpu, &tex, w, h).unwrap();
                        let frame = schim_core::RgbaFrame::new(w, h, scale, rgba).unwrap();
                        std::fs::write(path, crate::encode_png(&frame).unwrap()).unwrap();
                    }
                    layout
                };
                view.values.service.checked = true;
                view.values.service.result = Some((t.proxy_ok, false));
                view.status_message = t.form_draft_ok;
                let saved = render(&view, "draft");
                let save = saved
                    .buttons
                    .iter()
                    .find(|(kind, _)| *kind == SaveService)
                    .unwrap()
                    .1
                    .center();
                assert_eq!(saved.hit_test(save), Some(SaveService));
                view.values.service.result = Some((&error, true));
                view.status_message = t.form_draft_failed;
                view.status_is_error = true;
                render(&view, "failed");
                for (name, dialog, count) in [
                    ("alert", DialogView::Alert(&error), 1),
                    (
                        "unsaved",
                        DialogView::Unsaved {
                            proxy: true,
                            translation: true,
                        },
                        3,
                    ),
                    ("storage", DialogView::Alert(t.storage_blocked), 1),
                ] {
                    view.values.feedback = FeedbackView {
                        dialog: Some(dialog),
                        focus: count - 1,
                        progress: 1.,
                        ..Default::default()
                    };
                    let modal = render(&view, name);
                    assert_eq!(modal.hit_test(save), None);
                    assert!(modal.field_positions.is_empty() && modal.dropdown_items.is_empty());
                    assert_eq!(modal.buttons.len(), count);
                    for (action, r) in &modal.buttons {
                        assert!(matches!(action, DialogAction(_)));
                        assert!(
                            r.x >= 0. && r.y >= 0. && r.right() <= width && r.bottom() <= height
                        );
                        assert_eq!(modal.hit_test(r.center()), Some(*action));
                    }
                }
                view.values.feedback = FeedbackView::default();
                view.values.service = service(&models);
                view.status_message = t.form_dirty;
                view.status_is_error = false;
                view.active_category = SettingsCategory::Translation;
                let main = render(&view, "services");
                assert_eq!(main.hit_test(save), Some(SaveService));
                let editor = main
                    .field_positions
                    .iter()
                    .find(|(id, _, _)| *id == ServiceField::Name)
                    .unwrap()
                    .1;
                let saved = main
                    .body_actions
                    .iter()
                    .find(|(k, _)| *k == EditService(2))
                    .unwrap()
                    .1;
                assert!(saved.bottom() <= editor.y);
                view.body_scroll_y =
                    (editor.y - main.body_rect.y - 38.).clamp(0., main.body_max_scroll);
                view.open_dropdown = Some(DropdownId::TranslationModel);
                let menu = render(&view, "models");
                assert_eq!(menu.dropdown_items.len(), MODEL_PAGE + 1);
                for (kind, r) in &menu.dropdown_items {
                    assert!(r.y >= 0. && r.bottom() <= height);
                    assert_eq!(menu.hit_test(r.center()), Some(*kind));
                }
                view.open_dropdown = None;
                view.body_scroll_y = main.body_max_scroll;
                render(&view, "editor");
                view.values.feedback.dialog = Some(DialogView::Delete);
                let modal = render(&view, "delete");
                assert_eq!(modal.buttons.len(), 2);
                assert!(
                    modal
                        .buttons
                        .iter()
                        .all(|(k, _)| matches!(k, DialogAction(_)))
                );
                view.values.feedback = FeedbackView::default();
                view.active_category = SettingsCategory::Capture;
                view.body_scroll_y = 0.;
                view.status_message = t.settings_status_ready;
                view.values.service = ServiceView {
                    proxy_dirty: true,
                    translation_dirty: true,
                    ..Default::default()
                };
                // Selection and cursor now lead the Capture page.
                let capture = render(&view, "capture");
                assert!(
                    !capture
                        .buttons
                        .iter()
                        .any(|(k, _)| matches!(k, SaveService | RevertService))
                );
                let trigger = DropdownOption(DropdownId::WindowSnap, 1);
                let toggle = capture
                    .buttons
                    .iter()
                    .find(|(k, _)| *k == trigger)
                    .unwrap()
                    .1;
                assert_eq!(capture.hit_test(toggle.center()), Some(trigger));
            }
        }
    }
}
