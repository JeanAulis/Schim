//! Hover tooltips naming the icon-only toolbar buttons.
//!
//! The text is resolved from the active i18n catalog every time it is drawn, so a
//! language or shortcut change shows up on the next hover without any cache to reset.

use schim_core::i18n::{self, Strings};
use schim_core::{
    ColorRgba, FilterMode, HotkeyBinding, PointF, RectF, ShortcutConfig, ShortcutKey,
    ShortcutModifiers, ToolKind,
};
use vello::Scene;
use vello::kurbo::{Affine, RoundedRect, Stroke};
use vello::peniko::Fill;

use crate::canvas::to_kurbo_rect;
use crate::overlays::PinActionKind;
use crate::text::TextEngine;
use crate::theme::Palette;
use crate::toolbar::ToolbarButtonKind;

/// Which toolbar a button sits in: a few buttons do different things in each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarSurface {
    Capture,
    Pin,
}

fn primary(key: char, shift: bool) -> HotkeyBinding {
    HotkeyBinding::new(
        ShortcutModifiers {
            cmd: !cfg!(windows),
            ctrl: cfg!(windows),
            shift,
            ..ShortcutModifiers::NONE
        },
        ShortcutKey::Char(key),
    )
}

fn tool_name(t: &Strings, tool: ToolKind) -> &'static str {
    match tool {
        ToolKind::Select => t.tip_tool_select,
        ToolKind::Rect => t.tip_tool_rect,
        ToolKind::Ellipse => t.tip_tool_ellipse,
        ToolKind::Arrow => t.tip_tool_arrow,
        ToolKind::Pen => t.tip_tool_pen,
        ToolKind::Highlighter => t.tip_tool_highlighter,
        ToolKind::StepCounter => t.tip_tool_step,
        ToolKind::Mosaic => t.tip_tool_mosaic,
        ToolKind::Blur => t.tip_tool_blur,
        ToolKind::Text => t.tip_tool_text,
    }
}

fn color_name(t: &Strings, color: ColorRgba) -> Option<&'static str> {
    [
        (ColorRgba::RED, t.color_red),
        (ColorRgba::ORANGE, t.color_orange),
        (ColorRgba::YELLOW, t.color_yellow),
        (ColorRgba::GREEN, t.color_green),
        (ColorRgba::BLUE, t.color_blue),
        (ColorRgba::PURPLE, t.color_purple),
        (ColorRgba::WHITE, t.color_white),
        (ColorRgba::BLACK, t.color_black),
    ]
    .into_iter()
    .find_map(|(c, name)| (c == color).then_some(name))
}

/// Label for a button of the capture / Pin editing toolbar, with its shortcut if it has one.
pub fn toolbar_tooltip(
    kind: ToolbarButtonKind,
    surface: ToolbarSurface,
    shortcuts: &ShortcutConfig,
) -> Option<String> {
    toolbar_tooltip_with_strings(kind, surface, shortcuts, i18n::t())
}

fn toolbar_tooltip_with_strings(
    kind: ToolbarButtonKind,
    surface: ToolbarSurface,
    shortcuts: &ShortcutConfig,
    t: &Strings,
) -> Option<String> {
    let with_key = |template: &str, key: &str| i18n::fill(template, &[&key]);
    Some(match kind {
        ToolbarButtonKind::Tool(tool) => tool_name(t, tool).to_owned(),
        ToolbarButtonKind::FilterMode(FilterMode::Brush) => t.tip_filter_mode_brush.to_owned(),
        ToolbarButtonKind::FilterMode(FilterMode::Rect) => t.tip_filter_mode_rect.to_owned(),
        ToolbarButtonKind::ColorSwatch(c) => color_name(t, c)?.to_owned(),
        ToolbarButtonKind::StrokeDecrease => t.tip_stroke_decrease.to_owned(),
        ToolbarButtonKind::StrokeIndicator => t.tip_stroke_indicator.to_owned(),
        ToolbarButtonKind::StrokeIncrease => t.tip_stroke_increase.to_owned(),
        ToolbarButtonKind::Undo => with_key(t.tip_undo, &primary('Z', false).display_platform()),
        ToolbarButtonKind::Redo => with_key(t.tip_redo, &primary('Z', true).display_platform()),
        ToolbarButtonKind::Pin => with_key(t.tip_pin, &shortcuts.local_pin.display_platform()),
        ToolbarButtonKind::More => t.toolbar_more.to_owned(),
        ToolbarButtonKind::Ocr => with_key(
            t.tip_original_pixels,
            &with_key(t.tip_ocr, &shortcuts.local_ocr.display_platform()),
        ),
        ToolbarButtonKind::Scan => t.scan_tip.into(),
        ToolbarButtonKind::Watermark => t.watermark_tip.into(),
        ToolbarButtonKind::Translate => with_key(t.tip_original_pixels, t.tip_translate),
        ToolbarButtonKind::RecordMp4 => t.tip_record_mp4.to_owned(),
        ToolbarButtonKind::RecordGif => t.tip_record_gif.to_owned(),
        ToolbarButtonKind::ScrollCapture => with_key(
            t.tip_scroll_capture,
            &shortcuts.capture_scroll.display_platform(),
        ),
        // On the capture toolbar these three follow the user's after-capture shortcuts.
        ToolbarButtonKind::Save => match surface {
            ToolbarSurface::Capture => {
                with_key(t.tip_save, &shortcuts.capture_save.display_platform())
            }
            ToolbarSurface::Pin => with_key(t.tip_save, &primary('S', false).display_platform()),
        },
        ToolbarButtonKind::SaveAs => {
            let save_as_binding = primary('S', true);
            if surface == ToolbarSurface::Capture
                && shortcuts.capture_action_for(save_as_binding).is_some()
            {
                t.tip_save_as_no_key.to_owned()
            } else {
                with_key(t.tip_save_as, &save_as_binding.display_platform())
            }
        }
        ToolbarButtonKind::Copy => match surface {
            ToolbarSurface::Capture => {
                with_key(t.tip_confirm, &shortcuts.capture_copy.display_platform())
            }
            ToolbarSurface::Pin => with_key(t.tip_copy, &primary('C', false).display_platform()),
        },
        ToolbarButtonKind::Cancel => match surface {
            ToolbarSurface::Capture => {
                with_key(t.tip_cancel, &shortcuts.capture_cancel.display_platform())
            }
            ToolbarSurface::Pin => with_key(
                t.tip_done_editing,
                &shortcuts.local_edit_pin.display_platform(),
            ),
        },
    })
}

/// Label for a button of the Pin hover action bar, with its shortcut.
pub fn pin_action_tooltip(kind: PinActionKind, shortcuts: &ShortcutConfig) -> String {
    pin_action_tooltip_with_strings(kind, shortcuts, i18n::t())
}

fn pin_action_tooltip_with_strings(
    kind: PinActionKind,
    shortcuts: &ShortcutConfig,
    t: &Strings,
) -> String {
    let (template, key) = match kind {
        PinActionKind::EditToggle => (t.tip_pin_edit, shortcuts.local_edit_pin.display_platform()),
        PinActionKind::OcrToggle => (t.tip_ocr, shortcuts.local_ocr.display_platform()),
        PinActionKind::PassthroughToggle => (
            t.tip_pin_passthrough,
            shortcuts.local_passthrough.display_platform(),
        ),
        PinActionKind::Copy => (t.tip_copy, primary('C', false).display_platform()),
        PinActionKind::Close => (
            t.tip_pin_close,
            shortcuts.local_close_pin.display_platform(),
        ),
    };
    let label = i18n::fill(template, &[&key]);
    match kind {
        PinActionKind::PassthroughToggle => i18n::fill(
            t.tip_pin_unlock,
            &[&label, &shortcuts.global_unlock_pins.display_platform()],
        ),
        PinActionKind::OcrToggle => i18n::fill(t.tip_original_pixels, &[&label]),
        _ => label,
    }
}

const FONT_SIZE: f32 = 11.0;
const PAD_X: f32 = 7.0;
const PAD_Y: f32 = 4.0;
/// Space between the button and the bubble.
const OFFSET: f32 = 6.0;
/// Closest the bubble gets to the viewport edge.
const MARGIN: f32 = 4.0;

/// Where a `size` bubble for the button at `anchor` goes: centred below it, above it
/// when there is no room below, and always kept inside `viewport`.
fn place(size: (f32, f32), anchor: RectF, viewport: (f32, f32)) -> RectF {
    let (w, h) = size;
    let (vw, vh) = viewport;
    let x = (anchor.center().x - w * 0.5)
        .min(vw - w - MARGIN)
        .max(MARGIN);
    let below = anchor.bottom() + OFFSET;
    let above = anchor.y - OFFSET - h;
    let y = if below + h <= vh - MARGIN {
        below
    } else if above >= MARGIN {
        above
    } else {
        // Neither fits (a tiny Pin): stay on screen, overlapping the button if needed.
        (vh - h - MARGIN).max(MARGIN)
    };
    RectF::new(x, y, w, h)
}

/// Draws the tooltip bubble for the button at `anchor`, in the same
/// style as the toolbars. Coordinates are logical; `transform` maps them to pixels.
pub(crate) fn draw_tooltip(
    scene: &mut Scene,
    text_engine: &mut TextEngine,
    text: &str,
    anchor: RectF,
    viewport: (f32, f32),
    dark: bool,
    transform: Affine,
) -> RectF {
    let pal = Palette::resolve(dark);
    // Wrap only if a single line could not fit the viewport (very narrow Pins).
    let max_text = (viewport.0 - 2.0 * (MARGIN + PAD_X)).max(40.0);
    let layout = text_engine.build_layout(text, FONT_SIZE, pal.text_primary, Some(max_text));
    let (tw, th) = (layout.width(), layout.height());
    let rect = place(
        (tw.ceil() + PAD_X * 2.0, th.ceil() + PAD_Y * 2.0),
        anchor,
        viewport,
    );
    let shape = RoundedRect::from_rect(to_kurbo_rect(rect), 5.0);
    scene.fill(Fill::NonZero, transform, pal.bg_menu, None, &shape);
    scene.stroke(&Stroke::new(1.0), transform, pal.border_menu, None, &shape);
    TextEngine::paint(
        scene,
        &layout,
        PointF::new(rect.x + PAD_X, rect.y + PAD_Y),
        transform,
    );
    rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use schim_core::i18n::Locale;

    #[test]
    fn bubble_goes_below_then_above_and_stays_on_screen() {
        let viewport = (400.0, 300.0);
        let size = (120.0, 22.0);

        let mid = RectF::new(140.0, 100.0, 28.0, 28.0);
        let r = place(size, mid, viewport);
        assert_eq!(r.y, mid.bottom() + OFFSET);
        assert!((r.center().x - mid.center().x).abs() < 0.01);

        let low = RectF::new(140.0, 270.0, 28.0, 28.0);
        let r = place(size, low, viewport);
        assert_eq!(r.bottom(), low.y - OFFSET);

        for anchor in [
            RectF::new(0.0, 0.0, 28.0, 28.0),
            RectF::new(380.0, 280.0, 20.0, 20.0),
            RectF::new(-30.0, 120.0, 28.0, 28.0),
        ] {
            let r = place(size, anchor, viewport);
            assert!(r.x >= MARGIN && r.right() <= viewport.0 - MARGIN, "{r:?}");
            assert!(r.y >= MARGIN && r.bottom() <= viewport.1 - MARGIN, "{r:?}");
        }

        // A Pin too short for either side still keeps the bubble inside the window.
        let r = place(size, RectF::new(10.0, 5.0, 24.0, 22.0), (200.0, 40.0));
        assert!(r.y >= MARGIN && r.bottom() <= 40.0 - MARGIN, "{r:?}");
    }

    #[test]
    fn every_button_has_a_localized_label_with_its_shortcut() {
        let shortcuts = ShortcutConfig::default();
        let kinds = [
            ToolbarButtonKind::Tool(ToolKind::Select),
            ToolbarButtonKind::Tool(ToolKind::Text),
            ToolbarButtonKind::ColorSwatch(ColorRgba::WHITE),
            ToolbarButtonKind::StrokeDecrease,
            ToolbarButtonKind::StrokeIndicator,
            ToolbarButtonKind::StrokeIncrease,
            ToolbarButtonKind::Undo,
            ToolbarButtonKind::Redo,
            ToolbarButtonKind::Pin,
            ToolbarButtonKind::Ocr,
            ToolbarButtonKind::More,
            ToolbarButtonKind::Translate,
            ToolbarButtonKind::RecordMp4,
            ToolbarButtonKind::RecordGif,
            ToolbarButtonKind::Save,
            ToolbarButtonKind::SaveAs,
            ToolbarButtonKind::Copy,
            ToolbarButtonKind::Cancel,
        ];
        let surfaces = [ToolbarSurface::Capture, ToolbarSurface::Pin];

        let per_locale: Vec<Vec<String>> = Locale::ALL
            .into_iter()
            .map(|locale| {
                let t = locale.strings();
                let mut labels = Vec::new();
                for kind in kinds {
                    for surface in surfaces {
                        let label = toolbar_tooltip_with_strings(kind, surface, &shortcuts, t)
                            .unwrap_or_else(|| panic!("no label for {kind:?}"));
                        assert!(!label.contains("{}"), "unfilled placeholder in {label:?}");
                        labels.push(label);
                    }
                }
                labels.push(pin_action_tooltip_with_strings(
                    PinActionKind::PassthroughToggle,
                    &shortcuts,
                    t,
                ));
                labels
            })
            .collect();

        let [zh, en] = &per_locale[..] else {
            unreachable!()
        };
        assert_ne!(zh, en, "Chinese and English labels should differ");
        assert!(zh.contains(&"贴到屏幕  T".to_owned()), "{zh:?}");
        assert!(
            zh.iter()
                .any(|s| s.starts_with("翻译") && s.contains("原图")),
            "{zh:?}"
        );
        assert!(
            en.iter()
                .any(|s| s.starts_with("Translate") && s.contains("original")),
            "{en:?}"
        );
        assert!(
            en.iter().any(|s| s.starts_with("Click-Through  P")
                && s.contains(&shortcuts.global_unlock_pins.display_platform())),
            "{en:?}"
        );
        let copy_finish = if cfg!(windows) {
            "Copy and close  Enter"
        } else {
            "Copy and close  ↩"
        };
        assert!(en.contains(&copy_finish.to_owned()), "{en:?}");
        assert!(en.contains(&"Done Editing  E".to_owned()), "{en:?}");
        assert!(
            toolbar_tooltip_with_strings(
                ToolbarButtonKind::ColorSwatch(ColorRgba::new(1, 2, 3, 255)),
                ToolbarSurface::Pin,
                &shortcuts,
                Locale::En.strings()
            )
            .is_none()
        );

        // Save As omits the built-in ⇧⌘S hint if the user bound ⇧⌘S to another capture action.
        let mut custom = ShortcutConfig::default();
        custom
            .try_set(schim_core::ShortcutSlot::CaptureSave, primary('S', true))
            .unwrap();
        assert_eq!(
            toolbar_tooltip_with_strings(
                ToolbarButtonKind::SaveAs,
                ToolbarSurface::Capture,
                &custom,
                Locale::En.strings()
            )
            .as_deref(),
            Some("Save As…")
        );
    }
}
