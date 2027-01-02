//! CJK + Latin + OS modifier symbol text shaping and measurement via `parley`, rendered into `vello::Scene`.

use std::borrow::Cow;

use parley::{
    FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty,
};
use schim_core::{ColorFormat, ColorRgba, HotkeyBinding, PointF, i18n};
use vello::kurbo::Affine;
use vello::peniko::{Color, Fill};
use vello::{Glyph, Scene};

/// Ordered fallback stack ensuring CJK, Latin, UI geometric symbols (`✕`, `■`),
/// and Apple shortcut symbols (`⌘`, `⇧`, `⌥`, `⌃`) resolve to outline vector glyphs.
const UI_FONT_STACK: &str = "PingFang SC, Hiragino Sans GB, STHeiti, Helvetica Neue, Lucida Grande, Menlo, Apple Symbols, Segoe UI, Microsoft YaHei, Segoe UI Symbol, Noto Sans CJK SC, sans-serif";

/// Monospace-first fallback stack for aligned diagnostic logs and keycap labels.
const MONO_FONT_STACK: &str =
    "SF Mono, Menlo, Monaco, PingFang SC, Hiragino Sans GB, Apple Symbols, monospace";

/// Typographic parameters for structured UI hierarchy.
#[derive(Debug, Clone, Copy)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    pub color: ColorRgba,
    pub letter_spacing: f32,
    pub monospace: bool,
}

impl TextStyle {
    pub const fn new(size: f32, weight: u16, color: ColorRgba) -> Self {
        Self {
            size,
            weight,
            color,
            letter_spacing: 0.0,
            monospace: false,
        }
    }

    pub const fn with_letter_spacing(mut self, letter_spacing: f32) -> Self {
        self.letter_spacing = letter_spacing;
        self
    }

    pub const fn monospaced(mut self) -> Self {
        self.monospace = true;
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
enum LabelKey {
    Action(&'static str, ColorRgba),
    Picker(i18n::Locale, HotkeyBinding, ColorFormat),
}

struct ControlLabel {
    key: LabelKey,
    layout: Layout<[u8; 4]>,
}

/// Reusable text shaper supporting macOS CJK + Latin + shortcut symbol font fallback.
pub struct TextEngine {
    // One alternating slot: a shortcut hint before confirmation or the primary
    // action afterwards. Never retain pixel values or other document content.
    control_label: Option<Box<ControlLabel>>,
    translations:
        std::collections::HashMap<(String, u32, u32, u32, ColorRgba), (Layout<[u8; 4]>, f32)>,
    font_cx: FontContext,
    layout_cx: LayoutContext<[u8; 4]>,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    pub fn new() -> Self {
        Self {
            control_label: None,
            translations: Default::default(),
            font_cx: FontContext::new(),
            layout_cx: LayoutContext::new(),
        }
    }

    pub(crate) fn toolbar_label(
        &mut self,
        text: &'static str,
        color: ColorRgba,
    ) -> &Layout<[u8; 4]> {
        self.control_label(LabelKey::Action(text, color))
    }

    pub(crate) fn picker_hint(
        &mut self,
        binding: HotkeyBinding,
        format: ColorFormat,
    ) -> &Layout<[u8; 4]> {
        self.control_label(LabelKey::Picker(i18n::locale(), binding, format))
    }

    fn control_label(&mut self, key: LabelKey) -> &Layout<[u8; 4]> {
        if self.control_label.as_ref().is_none_or(|l| l.key != key) {
            let layout = match key {
                LabelKey::Action(text, color) => {
                    self.build_styled_layout(text, TextStyle::new(12., 600, color), None)
                }
                LabelKey::Picker(locale, binding, format) => {
                    let hint = i18n::fill(
                        locale.strings().picker_hint,
                        &[&binding.display_platform(), &format.label()],
                    );
                    self.build_layout(&hint, 10., ColorRgba::rgb(202, 205, 210), None)
                }
            };
            self.control_label = Some(Box::new(ControlLabel { key, layout }));
        }
        &self.control_label.as_ref().unwrap().layout
    }

    pub fn build_layout(
        &mut self,
        text: &str,
        font_size: f32,
        color: ColorRgba,
        max_width: Option<f32>,
    ) -> Layout<[u8; 4]> {
        self.build_styled_layout(text, TextStyle::new(font_size, 400, color), max_width)
    }

    pub fn build_styled_layout(
        &mut self,
        text: &str,
        style: TextStyle,
        max_width: Option<f32>,
    ) -> Layout<[u8; 4]> {
        let stack = if style.monospace {
            MONO_FONT_STACK
        } else {
            UI_FONT_STACK
        };
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, text, 1.0, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            Cow::Borrowed(stack),
        )));
        builder.push_default(StyleProperty::FontSize(style.size.max(6.0)));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(f32::from(
            style.weight,
        ))));
        if style.letter_spacing.abs() > 0.001 {
            builder.push_default(StyleProperty::LetterSpacing(style.letter_spacing));
        }
        builder.push_default(StyleProperty::Brush([
            style.color.r,
            style.color.g,
            style.color.b,
            style.color.a,
        ]));
        if style.monospace && max_width.is_some() {
            // Diagnostic messages can contain unbroken paths and identifiers.
            builder.push_default(StyleProperty::OverflowWrap(
                parley::style::OverflowWrap::Anywhere,
            ));
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(max_width);
        layout
    }

    pub fn measure_text(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.measure_styled_text(
            text,
            TextStyle::new(font_size, 400, ColorRgba::WHITE),
            max_width,
        )
    }

    pub fn measure_styled_text(
        &mut self,
        text: &str,
        style: TextStyle,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let layout = self.build_styled_layout(text, style, max_width);
        (layout.width().max(1.0), layout.height().max(style.size))
    }

    pub fn draw_text(
        &mut self,
        scene: &mut Scene,
        text: &str,
        origin: PointF,
        font_size: f32,
        color: ColorRgba,
        max_width: Option<f32>,
        base_transform: Affine,
    ) {
        self.draw_styled_text(
            scene,
            text,
            origin,
            TextStyle::new(font_size, 400, color),
            max_width,
            base_transform,
        );
    }

    pub fn draw_styled_text(
        &mut self,
        scene: &mut Scene,
        text: &str,
        origin: PointF,
        style: TextStyle,
        max_width: Option<f32>,
        base_transform: Affine,
    ) {
        if text.is_empty() {
            return;
        }
        let layout = self.build_styled_layout(text, style, max_width);
        Self::paint(scene, &layout, origin, base_transform);
    }

    fn fit_translation(&mut self, b: &schim_core::translation::Block) -> (Layout<[u8; 4]>, f32) {
        let mut low = 6.;
        let mut high = b.height.clamp(low, 96.);
        let mut best = self.build_layout(&b.text, low, b.fg, Some(b.rect.width));
        while high - low > 0.125 {
            let mid = (low + high) * 0.5;
            let layout = self.build_layout(&b.text, mid, b.fg, Some(b.rect.width));
            if layout.width() <= b.rect.width && layout.height() <= b.rect.height {
                low = mid;
                best = layout;
            } else {
                high = mid
            }
        }
        // If even 6pt cannot fit, scale the complete layout uniformly instead of cutting off lines.
        let scale = (b.rect.width / best.width().max(1.))
            .min(b.rect.height / best.height().max(1.))
            .min(1.);
        (best, scale)
    }

    pub(crate) fn draw_translation(
        &mut self,
        scene: &mut Scene,
        b: &schim_core::translation::Block,
        tr: Affine,
    ) {
        let key = (
            b.text.clone(),
            b.rect.width.to_bits(),
            b.rect.height.to_bits(),
            b.height.to_bits(),
            b.fg,
        );
        if !self.translations.contains_key(&key) {
            if self.translations.len() >= 512 {
                self.translations.clear()
            }
            let fit = self.fit_translation(b);
            self.translations.insert(key.clone(), fit);
        }
        let (layout, scale) = &self.translations[&key];
        let origin = Affine::translate((b.rect.x as f64, b.rect.y as f64));
        Self::paint(
            scene,
            layout,
            PointF::new(0., 0.),
            tr * origin * Affine::scale(*scale as f64),
        );
    }

    pub(crate) fn paint(
        scene: &mut Scene,
        layout: &Layout<[u8; 4]>,
        origin: PointF,
        base_transform: Affine,
    ) {
        let transform =
            base_transform * Affine::translate((f64::from(origin.x), f64::from(origin.y)));

        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
                    let run = glyph_run.run();
                    let glyph_style = glyph_run.style();
                    let [r, g, b, a] = glyph_style.brush;
                    let peniko_color = Color::from_rgba8(r, g, b, a);
                    let norm_coords: Vec<i16> = run
                        .normalized_coords()
                        .iter()
                        .map(|c| c.to_bits())
                        .collect();
                    let glyphs = glyph_run.positioned_glyphs().map(|g| Glyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
                    });
                    scene
                        .draw_glyphs(run.font())
                        .transform(transform)
                        .font_size(run.font_size())
                        .normalized_coords(&norm_coords)
                        .brush(peniko_color)
                        .draw(Fill::NonZero, glyphs);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::GpuContext;
    use crate::export::readback_rgba_texture;
    use vello::wgpu;

    #[test]
    fn picker_label_depends_on_the_binding_format_and_language() {
        use schim_core::{ShortcutKey, ShortcutModifiers};
        let mut te = TextEngine::new();
        let key = HotkeyBinding::new(
            ShortcutModifiers {
                ctrl: true,
                alt: true,
                shift: true,
                cmd: false,
            },
            ShortcutKey::F(11),
        );
        for locale in i18n::Locale::ALL {
            for format in [ColorFormat::Hex, ColorFormat::Oklch] {
                for binding in [HotkeyBinding::key_only(ShortcutKey::Char('C')), key] {
                    let label = te.control_label(LabelKey::Picker(locale, binding, format));
                    let width = label.full_width();
                    let expected = i18n::fill(
                        locale.strings().picker_hint,
                        &[&binding.display_platform(), &format.label()],
                    );
                    assert!(
                        expected.contains(&binding.display_platform())
                            && expected.contains(format.label())
                    );
                    assert_eq!(
                        width,
                        te.build_layout(&expected, 10., ColorRgba::WHITE, None)
                            .full_width()
                    );
                }
            }
        }
    }

    #[test]
    fn shapes_macos_modifier_symbols_and_cjk_without_tofu() {
        use vello::{AaConfig, RenderParams};

        let mut engine = TextEngine::new();
        let sample = "⇧⌘A ⌃⌥F5 ↩ ✕ ■ 区域截图 快捷键设置";
        let layout = engine.build_layout(sample, 16.0, ColorRgba::WHITE, None);

        let mut glyph_count = 0usize;
        let mut notdef_count = 0usize;
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
                    for g in glyph_run.positioned_glyphs() {
                        glyph_count += 1;
                        if g.id == 0 {
                            notdef_count += 1;
                        }
                    }
                }
            }
        }
        assert!(glyph_count > 0, "expected shaped glyphs for {sample:?}");
        assert_eq!(
            notdef_count, 0,
            "found {notdef_count} .notdef tofu glyphs in {sample:?}"
        );

        // Also verify GPU offscreen render of standalone "⌘" produces visible pixels.
        let gpu = GpuContext::global().expect("Metal GPU context");
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("schim-cmd-glyph-test"),
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut scene = Scene::new();
        engine.draw_text(
            &mut scene,
            "⌘",
            PointF::new(12.0, 12.0),
            32.0,
            ColorRgba::WHITE,
            None,
            Affine::IDENTITY,
        );
        {
            let mut renderer = gpu.renderer.lock().expect("renderer lock");
            renderer
                .render_to_texture(
                    &gpu.device,
                    &gpu.queue,
                    &scene,
                    &out_view,
                    &RenderParams {
                        base_color: Color::BLACK,
                        width: 64,
                        height: 64,
                        antialiasing_method: AaConfig::Area,
                    },
                )
                .expect("render ⌘ glyph");
        }
        let rgba = readback_rgba_texture(&gpu, &tex, 64, 64).expect("readback ⌘ texture");
        let bright_pixels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 180 && px[1] > 180 && px[2] > 180)
            .count();
        assert!(
            bright_pixels > 20,
            "expected rendered '⌘' glyph pixels, found {bright_pixels}"
        );
    }
}

#[test]
fn long_translation_fits_without_repeated_shaping() {
    let mut te = TextEngine::new();
    let b = schim_core::translation::Block {
        rect: schim_core::RectF::new(0., 0., 70., 12.),
        source: String::new(),
        text: "A long translation that needs more than one line. ".repeat(3),
        fg: ColorRgba::WHITE,
        bg: ColorRgba::BLACK,
        height: 12.,
    };
    for _ in 0..2 {
        te.draw_translation(&mut Scene::new(), &b, Affine::IDENTITY)
    }
    assert_eq!(te.translations.len(), 1);
    let (layout, scale) = te.translations.values().next().unwrap();
    assert!(layout.height() * scale <= 12.001 && layout.width() * scale <= 70.001 && *scale > 0.);
}
