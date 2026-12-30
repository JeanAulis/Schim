//! Native visual checks reuse the settings fixture as a synthetic desktop.
//! No screen capture, personal settings, clipboard or network calls.
use super::{draw_settings_panel, service_panel};
use crate::{
    BaseDraw, BaseLayer, CaptureOverlayView, FilterPipelineCache, GpuContext, PinWindowView, Scene,
    TextEngine, ToolbarButtonKind as Button, ToolbarControls, draw_capture_overlay,
    draw_pin_window, encode_png, estimate_pin_toolbar_height, export_document_rgba,
    pin_base_dest_phys, readback_rgba_texture,
};
use schim_core::{
    AnnotationNode, ArrowStyle, ColorFormat, ColorRgba, FilterMode, PhysicalRect, PointF, RectF,
    RgbaFrame, SchimDocument, SettingsCategory, ShortcutConfig, ToolKind, i18n,
};
use std::{path::PathBuf, sync::Arc};

fn render(
    gpu: &GpuContext,
    scene: &Scene,
    size: (f32, f32),
    scale: f32,
    base: Option<BaseDraw<'_>>,
) -> RgbaFrame {
    let (w, h) = (
        (size.0 * scale).round() as u32,
        (size.1 * scale).round() as u32,
    );
    let texture = gpu.render_scene_to_texture(scene, w, h, base).unwrap();
    RgbaFrame::new(
        w,
        h,
        scale,
        readback_rgba_texture(gpu, &texture, w, h).unwrap(),
    )
    .unwrap()
}

#[test]
#[ignore = "Requires offscreen GPU and SCHIM_PREVIEW_DIR"]
fn editor_controls_never_change_export_or_move_the_pin() {
    let output = PathBuf::from(std::env::var_os("SCHIM_PREVIEW_DIR").unwrap());
    let gpu = GpuContext::global().unwrap();
    let mut filters = FilterPipelineCache::new(gpu.clone());
    let mut te = TextEngine::new();
    let mut scene = Scene::new();
    let shortcuts = ShortcutConfig::default();
    for (locale, dark, scale) in [
        (i18n::Locale::ZhHans, false, 1.),
        (i18n::Locale::En, true, 1.25),
        (i18n::Locale::ZhHans, true, 1.5),
        (i18n::Locale::En, false, 2.),
    ] {
        let _locale = crate::test_locale(locale);
        let save = |name: &str, w: f32, image: &RgbaFrame| {
            let mode = if dark { "dark" } else { "light" };
            std::fs::write(
                output.join(format!("{name}-{locale:?}-{mode}-{w}.png")),
                encode_png(image).unwrap(),
            )
            .unwrap();
        };
        for (size, selection) in [
            ((900., 584.), RectF::new(122., 147., 656., 306.)),
            ((680., 480.), RectF::new(90., 132., 500., 224.)),
        ] {
            let mut panel = service_panel(&shortcuts);
            panel.dark = dark;
            panel.active_category = SettingsCategory::Capture;
            panel.viewport_logical = size;
            panel.scale_factor = scale;
            draw_settings_panel(&mut scene, &panel, &mut te);
            let frame = Arc::new(render(&gpu, &scene, size, scale, None));
            let base = BaseLayer::from_frame(&gpu, &frame);
            let crop = PhysicalRect::new(
                (selection.x * scale).round() as i32,
                (selection.y * scale).round() as i32,
                (selection.width * scale).round() as u32,
                (selection.height * scale).round() as u32,
            );
            let mut doc = SchimDocument::new(1, frame.clone(), crop);
            if size.0 == 680. {
                use schim_core::{HotkeyBinding, ShortcutKey, ShortcutModifiers, ShortcutSlot};
                let mut custom = shortcuts.clone();
                let binding = HotkeyBinding::new(
                    ShortcutModifiers {
                        ctrl: true,
                        alt: true,
                        shift: true,
                        cmd: false,
                    },
                    ShortcutKey::F(11),
                );
                custom
                    .try_set(ShortcutSlot::LocalCopyColor, binding)
                    .unwrap();
                for (name, color_format, keys, pt) in [
                    (
                        "Picker",
                        ColorFormat::Hex,
                        &shortcuts,
                        PointF::new(24., 26.),
                    ),
                    (
                        "PickerCustom",
                        ColorFormat::Oklch,
                        &custom,
                        PointF::new(674., 475.),
                    ),
                ] {
                    let picker = CaptureOverlayView {
                        viewport_logical: size,
                        scale_factor: scale,
                        doc: &doc,
                        base_frame: &frame,
                        filters: &Default::default(),
                        selection_rect: None,
                        selection_confirmed: false,
                        hovered_window: None,
                        active_tool: ToolKind::Select,
                        filter_mode: FilterMode::Brush,
                        active_color: ColorRgba::RED,
                        stroke_width: 3.,
                        cursor_logical: pt,
                        color_format,
                        show_loupe: true,
                        hidden_text_node: None,
                        ocr_mode: false,
                        ocr_selected_rects: &[],
                        show_tooltip: false,
                        toolbar_controls: Default::default(),
                        show_stroke_hud: false,
                        shortcuts: keys,
                    };
                    let layout = draw_capture_overlay(&mut scene, &picker, &mut te);
                    assert!(layout.buttons.is_empty());
                    let base_rect = RectF::new(0., 0., frame.width as f32, frame.height as f32);
                    let screen = render(&gpu, &scene, size, scale, Some(base.placement(base_rect)));
                    save(name, size.0, &screen);
                }
            }
            doc.add_node(AnnotationNode::Arrow {
                id: 0,
                start: PointF::new(selection.x + 45., selection.y + 74.),
                end: PointF::new(selection.x + 224., selection.y + 40.),
                ctrl: None,
                style: ArrowStyle {
                    color: ColorRgba::RED,
                    stroke_width: 3.,
                    head_size: 12.,
                },
            });
            let export = |doc: &mut SchimDocument,
                          filters: &mut FilterPipelineCache,
                          te: &mut TextEngine| {
                export_document_rgba(&gpu, filters, te, doc, Some(&base)).unwrap()
            };
            let reference = export(&mut doc, &mut filters, &mut te);
            for expanded in [false, true] {
                if expanded && size.0 > 680. {
                    continue;
                }
                let controls = ToolbarControls {
                    dark,
                    expanded,
                    focus: expanded.then_some(Button::RecordGif),
                    prefer_top: false,
                };
                let view = CaptureOverlayView {
                    viewport_logical: size,
                    scale_factor: scale,
                    doc: &doc,
                    base_frame: &frame,
                    filters: &Default::default(),
                    selection_rect: Some(selection),
                    selection_confirmed: true,
                    hovered_window: None,
                    active_tool: ToolKind::Arrow,
                    filter_mode: FilterMode::Brush,
                    active_color: ColorRgba::RED,
                    stroke_width: 3.,
                    cursor_logical: selection.center(),
                    color_format: ColorFormat::Hex,
                    show_loupe: false,
                    hidden_text_node: None,
                    ocr_mode: false,
                    ocr_selected_rects: &[],
                    show_tooltip: false,
                    toolbar_controls: controls,
                    show_stroke_hud: false,
                    shortcuts: &shortcuts,
                };
                let layout = draw_capture_overlay(&mut scene, &view, &mut te);
                assert_eq!(layout.expanded, expanded);
                assert!(layout.primary_rect.y >= selection.bottom() + 10.);
                assert!(
                    layout.bar_rect.right() <= size.0 - 6.
                        && layout.bar_rect.bottom() <= size.1 - 6.
                );
                let screen = render(
                    &gpu,
                    &scene,
                    size,
                    scale,
                    Some(base.placement(RectF::new(
                        0.,
                        0.,
                        frame.width as f32,
                        frame.height as f32,
                    ))),
                );
                save(if expanded { "More" } else { "Capture" }, size.0, &screen);
                if !expanded && size.0 == 900. {
                    let color = match (dark, locale) {
                        (false, i18n::Locale::ZhHans) => ColorRgba::WHITE,
                        (false, i18n::Locale::En) => ColorRgba::YELLOW,
                        (true, i18n::Locale::ZhHans) => ColorRgba::BLACK,
                        (true, i18n::Locale::En) => ColorRgba::BLUE,
                    };
                    let ink = CaptureOverlayView {
                        active_color: color,
                        ..view
                    };
                    let palette = draw_capture_overlay(&mut scene, &ink, &mut te);
                    assert_eq!(palette.secondary_rect, layout.secondary_rect);
                    let full = RectF::new(0., 0., frame.width as f32, frame.height as f32);
                    let screen = render(&gpu, &scene, size, scale, Some(base.placement(full)));
                    for b in &palette.buttons {
                        let center = b.rect.center();
                        let (x, expected) = match b.kind {
                            Button::ColorSwatch(swatch) => (center.x, swatch),
                            Button::StrokeIndicator => (b.rect.x + 10., color),
                            _ => continue,
                        };
                        let sample =
                            screen.get_pixel((x * scale) as u32, (center.y * scale) as u32);
                        assert_eq!(sample, Some(expected), "{:?} at {scale}x", b.kind);
                    }
                    save("Ink", size.0, &screen);
                }
                if !expanded && size.0 == 680. {
                    let resize = CaptureOverlayView {
                        active_tool: ToolKind::Select,
                        cursor_logical: PointF::new(selection.right(), selection.bottom()),
                        show_loupe: true,
                        ..view
                    };
                    let resized = draw_capture_overlay(&mut scene, &resize, &mut te);
                    assert_eq!(resized.primary_rect, layout.primary_rect);
                    let full = RectF::new(0., 0., frame.width as f32, frame.height as f32);
                    let screen = render(&gpu, &scene, size, scale, Some(base.placement(full)));
                    save("Resize", size.0, &screen);
                }
            }
            if size.0 == 900. {
                let layer = BaseLayer::from_frame_region(&gpu, &frame, crop).unwrap();
                for width in [340., 449., 594.] {
                    let zoom = width / selection.width;
                    let image = (width, selection.height * zoom);
                    let mut origin = None;
                    for (edit, expanded) in [(false, false), (true, false), (true, true)] {
                        let height = if edit {
                            estimate_pin_toolbar_height(width) + 12.
                        } else {
                            0.
                        };
                        let viewport = (width, image.1 + height);
                        let view = PinWindowView {
                            viewport_logical: viewport,
                            image_logical: image,
                            zoom,
                            scale_factor: scale,
                            doc: &doc,
                            filters: &Default::default(),
                            is_editing: edit,
                            is_hovered: true,
                            hover_point: None,
                            ocr_mode: false,
                            ocr_selected_rects: &[],
                            active_tool: ToolKind::Arrow,
                            filter_mode: FilterMode::Brush,
                            active_color: ColorRgba::RED,
                            stroke_width: 3.,
                            hidden_text_node: None,
                            show_tooltip: false,
                            shortcuts: &shortcuts,
                            toolbar_controls: ToolbarControls {
                                dark,
                                expanded,
                                ..Default::default()
                            },
                        };
                        let layout = draw_pin_window(&mut scene, &view, &mut te);
                        assert_eq!(layout.toolbar.expanded, expanded);
                        assert_eq!(layout.action_buttons.len(), if edit { 0 } else { 5 });
                        let (dest, src) = pin_base_dest_phys(&view, layer.width(), layer.height());
                        assert_eq!(*origin.get_or_insert((dest, src)), (dest, src));
                        let pin = render(
                            &gpu,
                            &scene,
                            viewport,
                            scale,
                            Some(BaseDraw {
                                layer: &layer,
                                dest,
                                src,
                            }),
                        );
                        save(
                            if expanded {
                                "PinMore"
                            } else if edit {
                                "PinEdit"
                            } else {
                                "Pin"
                            },
                            width,
                            &pin,
                        );
                    }
                }
            }
            let after = export(&mut doc, &mut filters, &mut te);
            assert_eq!((after.width, after.height), (crop.width, crop.height));
            assert!(
                reference.data == after.data,
                "UI leaked into output at scale {scale}"
            );
            filters.release_layer(base.id());
        }
    }
}

#[test]
#[ignore = "Requires offscreen GPU and SCHIM_PREVIEW_DIR"]
fn recording_and_scroll_previews_keep_the_thumbnail_clear() {
    use crate::{
        RecordingDoneHudView, RecordingHudView, ScrollHudView, ScrollWarning,
        draw_recording_done_hud, draw_recording_hud, draw_scroll_capture_hud,
    };
    use schim_core::recording::RecordingClipboardState as State;
    let dir = PathBuf::from(std::env::var_os("SCHIM_PREVIEW_DIR").unwrap());
    let gpu = GpuContext::global().unwrap();
    let mut te = TextEngine::new();
    let mut scene = Scene::new();
    let shortcuts = ShortcutConfig::default();
    for locale in i18n::Locale::ALL {
        let _locale = crate::test_locale(locale);
        for dark in [false, true] {
            let scale = 2.;
            let save = |name: &str, image: &RgbaFrame| {
                let mode = if dark { "dark" } else { "light" };
                std::fs::write(
                    dir.join(format!("HUD-{locale:?}-{mode}-{name}.png")),
                    encode_png(image).unwrap(),
                )
                .unwrap();
            };
            for (name, gif, paused) in [
                ("mp4", false, false),
                ("gif", true, false),
                ("paused", true, true),
            ] {
                let size = (if gif { 280. } else { 226. }, 40.);
                draw_recording_hud(
                    &mut scene,
                    &RecordingHudView {
                        viewport_logical: size,
                        scale_factor: scale,
                        elapsed_secs: 3883,
                        format_label: if gif { "GIF" } else { "MP4" },
                        is_paused: paused,
                        supports_pause: gif,
                        dark,
                        hovered_button: None,
                    },
                    &mut te,
                );
                save(name, &render(&gpu, &scene, size, scale, None));
            }
            for state in [
                State::Saved,
                State::SavedAndCopied,
                State::CopySkipped,
                State::CopyFailed,
                State::Copied,
            ] {
                let size = (340., 40.);
                draw_recording_done_hud(
                    &mut scene,
                    &RecordingDoneHudView {
                        viewport_logical: size,
                        scale_factor: scale,
                        format_label: "MP4",
                        state,
                        dark,
                        hovered_button: None,
                    },
                    &mut te,
                );
                save(
                    &format!("{state:?}"),
                    &render(&gpu, &scene, size, scale, None),
                );
            }
            let mut panel = service_panel(&shortcuts);
            panel.active_category = SettingsCategory::Capture;
            panel.dark = dark;
            panel.scale_factor = 1.;
            draw_settings_panel(&mut scene, &panel, &mut te);
            let frame = render(&gpu, &scene, panel.viewport_logical, 1., None);
            let layer = BaseLayer::from_frame(&gpu, &frame);
            for (name, warning) in [
                ("Scroll", None),
                ("Fast", Some(ScrollWarning::TooFast)),
                ("Limit", Some(ScrollWarning::Limit)),
                ("Interrupted", Some(ScrollWarning::Interrupted)),
            ] {
                let size = (224., 312.);
                let aspect = frame.width as f32 / frame.height as f32;
                let layout = draw_scroll_capture_hud(
                    &mut scene,
                    &ScrollHudView {
                        viewport_logical: size,
                        scale_factor: scale,
                        stitched_width: 1280,
                        stitched_height: 7680,
                        frame_count: 14,
                        preview_aspect: Some(aspect),
                        warning,
                        dark,
                        hovered_button: None,
                    },
                    &mut te,
                );
                let pr = layout.preview_rect;
                let dest = RectF::new(
                    pr.x * scale,
                    pr.y * scale,
                    pr.width * scale,
                    pr.width * scale / aspect,
                );
                let image = render(&gpu, &scene, size, scale, Some(layer.placement(dest)));
                let clean = render(
                    &gpu,
                    &Scene::new(),
                    size,
                    scale,
                    Some(layer.placement(dest)),
                );
                for (x, y) in [(0.1, 0.1), (0.5, 0.5), (0.9, 0.9)] {
                    let x = (dest.x + dest.width * x) as u32;
                    let y = (dest.y + dest.height * y) as u32;
                    assert_eq!(image.get_pixel(x, y), clean.get_pixel(x, y));
                }
                save(name, &image);
            }
        }
    }
}
