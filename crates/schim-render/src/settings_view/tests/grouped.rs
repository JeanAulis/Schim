use super::*;
use SettingsButtonKind as Button;
use SettingsCategory as Category;

fn preview(scene: &Scene, view: &SettingsPanelView<'_>, name: &str) {
    let Some(dir) = std::env::var_os("SCHIM_PREVIEW_DIR") else {
        return;
    };
    let gpu = crate::GpuContext::global().unwrap();
    let (w, h) = view.viewport_logical;
    let scale = view.scale_factor;
    let path = std::path::PathBuf::from(dir).join(format!(
        "A-{:?}-{}-{w}-{name}.png",
        i18n::locale(),
        if view.dark { "dark" } else { "light" }
    ));
    let (width, height) = ((w * scale) as u32, (h * scale) as u32);
    let texture = gpu
        .render_scene_to_texture(scene, width, height, None)
        .unwrap();
    let pixels = crate::readback_rgba_texture(&gpu, &texture, width, height).unwrap();
    let frame = schim_core::RgbaFrame::new(width, height, scale, pixels).unwrap();
    std::fs::write(path, crate::encode_png(&frame).unwrap()).unwrap();
}

#[test]
fn grouped_settings_preserve_order_hit_targets_and_window_sizes() {
    let mut scene = Scene::new();
    let mut te = TextEngine::new();
    let shortcuts = ShortcutConfig::default();
    let previous = i18n::locale();
    for locale in i18n::Locale::ALL {
        i18n::set_locale(locale);
        for dark in [false, true] {
            for (width, height, side, top) in [(820., 584., 176., 52.), (680., 480., 156., 46.)] {
                let mut view = service_panel(&shortcuts);
                view.viewport_logical = (width, height);
                view.dark = dark;
                view.scale_factor = if width == 680. { 1.25 } else { 1. };
                view.status_message = locale.strings().settings_status_ready;
                view.update_notes_range = Some(("0.6.0", env!("CARGO_PKG_VERSION")));
                for dest in Category::ALL
                    .into_iter()
                    .map(Destination::Page)
                    .chain([Destination::Updates])
                {
                    view.active_category = dest.category();
                    view.values.navigation.updates = dest.is_updates();
                    let layout = draw_settings_panel(&mut scene, &view, &mut te);
                    assert_eq!(
                        layout.body_rect,
                        RectF::new(side, top, width - side, height - top - 44.)
                    );
                    let mut end = 0.;
                    for kind in [Button::FindSettings]
                        .into_iter()
                        .chain(Category::ALL.map(Button::SidebarCategory))
                        .chain([Button::ShowUpdates, Button::OpenFeedback])
                    {
                        let (_, rect) = layout.buttons.iter().find(|(k, _)| *k == kind).unwrap();
                        assert!(rect.y >= end && rect.right() <= side && rect.bottom() < height);
                        assert_eq!(layout.hit_test(rect.center()), Some(kind));
                        end = rect.bottom();
                    }
                    if dest == Destination::Page(Category::General) {
                        assert!(
                            layout
                                .body_actions
                                .iter()
                                .any(|(k, _)| *k == Button::OpenUpdates)
                        );
                        assert!(
                            !layout
                                .body_actions
                                .iter()
                                .any(|(k, _)| *k == Button::CheckForUpdates)
                        );
                    }
                    if dest == Destination::Page(Category::Capture) {
                        for (id, n) in [
                            (DropdownId::DefaultColor, COLOR_PRESETS.len()),
                            (DropdownId::StrokeWidth, STROKE_WIDTH_PRESETS.len()),
                        ] {
                            for i in 0..n {
                                let key = Button::DropdownOption(id, i);
                                let (_, rect) = layout
                                    .buttons
                                    .iter()
                                    .find(|(k, _)| *k == key)
                                    .unwrap_or_else(|| {
                                        panic!(
                                            "{key:?} not visible {width} {locale:?} {:?}",
                                            layout.body_actions.iter().find(|(k, _)| *k == key)
                                        )
                                    });
                                assert_eq!(layout.hit_test(rect.center()), Some(key));
                                assert!(rect.width >= 24. && rect.height >= 24.);
                            }
                        }
                        assert!(
                            layout
                                .body_actions
                                .iter()
                                .any(|(k, _)| *k == Button::ShowFolders)
                        );
                    }
                    for (k, rect) in &layout.buttons {
                        assert!(
                            rect.x >= 0.
                                && rect.y >= 0.
                                && rect.right() <= width + 0.1
                                && rect.bottom() <= height + 0.1,
                            "out of bounds: {k:?} {rect:?} on {dest:?}"
                        );
                        assert_eq!(
                            layout.hit_test(rect.center()),
                            Some(*k),
                            "occluded: {k:?} on {dest:?} {locale:?} {width}"
                        );
                    }
                    let name = if dest.is_updates() {
                        "Updates".into()
                    } else {
                        format!("{:?}", dest.category())
                    };
                    preview(&scene, &view, &name);
                }
            }
        }
    }
    i18n::set_locale(previous);
}

#[test]
fn bilingual_search_does_not_touch_settings_or_enable_disabled_actions() {
    let mut scene = Scene::new();
    let mut te = TextEngine::new();
    let shortcuts = ShortcutConfig::default();
    let mut search = SettingsSearch::default();
    let mut view = service_panel(&shortcuts);
    view.viewport_logical = (680., 480.);
    view.scale_factor = 1.25;
    for (needle, dest) in [
        (
            "长图",
            Destination::Preference(Category::Capture, DropdownId::ScrollCaptureRateMode),
        ),
        (
            "scroll",
            Destination::Preference(Category::Capture, DropdownId::ScrollCaptureRateMode),
        ),
        ("目录", Destination::Folders),
        (
            "JPEG",
            Destination::Preference(Category::Capture, DropdownId::ScreenshotFormat),
        ),
        ("config.toml", Destination::Config),
        (
            "theme",
            Destination::Preference(Category::General, DropdownId::Appearance),
        ),
        (
            "alpha",
            Destination::Preference(Category::General, DropdownId::UpdateChannel),
        ),
    ] {
        search.select_all = true;
        search.edit(needle, false, false);
        search.refresh(&shortcuts);
        assert_eq!(search.current(), Some(dest), "{needle}");
        view.active_category = dest.category();
        view.values.navigation.target = Some(dest);
        view.values.navigation.updates = dest.is_updates();
        let layout = draw_settings_panel(&mut scene, &view, &mut te);
        assert!(layout.target_rect.is_some(), "{dest:?} has no target");
    }
    view.active_category = Category::Capture;
    view.values.navigation = SettingsNavigation {
        target: Some(Destination::Preference(
            Category::Capture,
            DropdownId::JpegQuality,
        )),
        ..Default::default()
    };
    view.values.screenshot_format = ScreenshotFormat::Png;
    let layout = draw_settings_panel(&mut scene, &view, &mut te);
    assert!(layout.target_rect.is_some());
    assert!(
        !layout
            .body_actions
            .iter()
            .any(|(k, _)| *k == Button::DropdownTrigger(DropdownId::JpegQuality))
    );
    for slot in ShortcutSlot::ALL {
        let mut view = service_panel(&shortcuts);
        view.active_category = Category::Shortcuts;
        view.values.navigation.target = Some(Destination::Shortcut(slot));
        let result = draw_settings_panel(&mut scene, &view, &mut te);
        assert!(result.target_rect.is_some(), "{slot:?}");
    }
    for needle in ["scroll", "no_matching_label_123456789"] {
        search.select_all = true;
        search.edit(needle, false, false);
        search.refresh(&shortcuts);
        let mut view = service_panel(&shortcuts);
        view.values.navigation.search = Some(&search);
        view.open_dropdown = Some(DropdownId::Appearance);
        let layout = draw_settings_panel(&mut scene, &view, &mut te);
        assert!(layout.search_caret.is_some());
        assert!(layout.body_actions.is_empty() && layout.dropdown_items.is_empty());
        assert_eq!(layout.hit_test(PointF::new(14., 50.)), None);
        assert_eq!(search.current().is_some(), needle == "scroll");
        for (k, r) in layout.buttons {
            assert!(matches!(
                k,
                Button::SearchItem(_) | Button::CancelModal | Button::ModalPanel
            ));
            assert!(r.bottom() <= view.viewport_logical.1);
        }
        if needle == "scroll" {
            preview(&scene, &view, "Search");
        }
    }
}
