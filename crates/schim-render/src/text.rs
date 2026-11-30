//! CJK + Latin text shaping and measurement via `parley`, rendered into `vello::Scene`.

use parley::{FontContext, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use schim_core::{ColorRgba, PointF};
use vello::kurbo::Affine;
use vello::peniko::{Color, Fill};
use vello::{Glyph, Scene};

/// Reusable text shaper supporting macOS CJK + Latin system font fallback.
pub struct TextEngine {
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
            font_cx: FontContext::new(),
            layout_cx: LayoutContext::new(),
        }
    }

    pub fn build_layout(
        &mut self,
        text: &str,
        font_size: f32,
        color: ColorRgba,
        max_width: Option<f32>,
    ) -> Layout<[u8; 4]> {
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.font_cx, text, 1.0, true);
        builder.push_default(StyleProperty::FontSize(font_size.max(8.0)));
        builder.push_default(StyleProperty::Brush([color.r, color.g, color.b, color.a]));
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
        let layout = self.build_layout(text, font_size, ColorRgba::WHITE, max_width);
        (layout.width().max(1.0), layout.height().max(font_size))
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
        if text.is_empty() {
            return;
        }
        let layout = self.build_layout(text, font_size, color, max_width);
        let transform = base_transform * Affine::translate((f64::from(origin.x), f64::from(origin.y)));

        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(glyph_run) = item {
                    let run = glyph_run.run();
                    let style = glyph_run.style();
                    let [r, g, b, a] = style.brush;
                    let peniko_color = Color::from_rgba8(r, g, b, a);
                    let norm_coords: Vec<i16> = run
                        .normalized_coords()
                        .iter()
                        .map(|c| c.to_bits())
                        .collect();
                    let glyphs = glyph_run.positioned_glyphs().map(|g| Glyph {
                        id: g.id.into(),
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
