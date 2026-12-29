mod providers;
use crate::{ColorRgba as Color, OcrDocument, RectF, RgbaFrame};
pub use providers::{Directory, PROVIDERS, Provider};

#[derive(Clone, Debug)]
pub struct Block {
    pub rect: RectF,
    pub source: String,
    pub text: String,
    pub bg: Color,
    pub fg: Color,
    pub height: f32,
}

pub fn paragraphs(doc: &OcrDocument, image: &RgbaFrame) -> Vec<Block> {
    let mut blocks: Vec<Block> = vec![];
    let mut lines: Vec<_> = doc.lines.iter().collect();
    lines.sort_by(|a, b| {
        let a = a.quad.bounding_rect();
        let b = b.quad.bounding_rect();
        a.y.total_cmp(&b.y).then_with(|| a.x.total_cmp(&b.x))
    });
    for line in lines {
        let r = line.quad.bounding_rect();
        if line.text.trim().is_empty() || r.width <= 0. || r.height <= 0. {
            continue;
        }
        if let Some(b) = blocks.iter_mut().rev().find(|b| {
            let a = b.rect;
            let h = b.height;
            (0.76..1.32).contains(&(r.height / h))
                && (-0.15..0.85).contains(&((r.y - a.bottom()) / h))
                && a.right().min(r.right()) > a.x.max(r.x)
                && ((a.x - r.x).abs() < h
                    || (a.height < 1.4 * h && (0.0..=2.5 * h).contains(&(a.x - r.x)))
                    || ((a.right() - r.right()).abs() < h && (a.x - r.x).abs() < 2.5 * h))
        }) {
            b.rect = b.rect.union(r);
            let cjk = |c: char| matches!(c as u32,0x3000..=0x30ff|0x3400..=0x9fff|0xac00..=0xd7af|0xf900..=0xfaff|0xff00..=0xffef|0x20000..=0x323af);
            if !b.source.ends_with(cjk) && !line.text.trim().starts_with(cjk) {
                b.source.push(' ');
            }
            b.source.push_str(line.text.trim());
        } else {
            blocks.push(Block {
                rect: r,
                height: r.height,
                source: line.text.trim().into(),
                text: String::new(),
                fg: Color::BLACK,
                bg: Color::WHITE,
            })
        }
    }
    for b in &mut blocks {
        sample(b, image)
    }
    blocks
}
fn light(c: Color) -> i32 {
    (299 * c.r as i32 + 587 * c.g as i32 + 114 * c.b as i32) / 1000
}
fn sample(b: &mut Block, f: &RgbaFrame) {
    let r = b.rect;
    let s = f.scale_factor;
    let x0 = ((r.x * s) as u32).saturating_sub(2);
    let y0 = ((r.y * s) as u32).saturating_sub(2);
    let x1 = ((r.right() * s + 2.) as u32).min(f.width);
    let y1 = ((r.bottom() * s + 2.) as u32).min(f.height);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let pixel = |x: u32, y: u32| {
        let i = ((y * f.width + x) * 4) as usize;
        Color::rgb(f.data[i], f.data[i + 1], f.data[i + 2])
    };
    let mut ring: Vec<_> = (x0..x1)
        .flat_map(|x| [pixel(x, y0), pixel(x, y1 - 1)])
        .chain((y0..y1).flat_map(|y| [pixel(x0, y), pixel(x1 - 1, y)]))
        .collect();
    ring.sort_unstable_by_key(|c| light(*c));
    let bg = ring[ring.len() / 2];
    let l = light(bg);
    b.bg = if ring
        .iter()
        .filter(|c| {
            c.r.abs_diff(bg.r)
                .max(c.g.abs_diff(bg.g))
                .max(c.b.abs_diff(bg.b))
                > 24
        })
        .count()
        > ring.len() / 8
    {
        bg.with_alpha(238)
    } else {
        bg
    };
    // A bounded sample at the 95th percentile ignores isolated high contrast noise.
    let stride = (((x1 - x0) as f64 * (y1 - y0) as f64 / 4096.).sqrt().ceil() as usize).max(1);
    let mut samples = Vec::new();
    for y in (y0..y1).step_by(stride) {
        for x in (x0..x1).step_by(stride) {
            samples.push(pixel(x, y))
        }
    }
    let n = (samples.len() - 1) * 95 / 100;
    let ink = *samples
        .select_nth_unstable_by_key(n, |c| (light(*c) - l).abs())
        .1;
    let contrast = |c| {
        let a = luminance(c);
        let b = luminance(bg);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    let black = Color::rgb(0, 0, 0);
    b.fg = if contrast(ink) >= 4.5 {
        ink
    } else if contrast(black) > contrast(Color::WHITE) {
        black
    } else {
        Color::WHITE
    };
}

fn luminance(c: Color) -> f32 {
    let channel = |u: u8| {
        let x = u as f32 / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

#[test]
fn unordered_indented_cjk_lines() {
    use crate::{OcrLine, OcrQuad};
    let mut d = OcrDocument::default();
    for (x, y, text) in [(0., 12., "段落"), (20., 0., "中文")] {
        d.lines.push(OcrLine {
            text: text.into(),
            quad: OcrQuad::from_rect(RectF::new(x, y, 55., 10.)),
            confidence: 1.,
            words: vec![],
        });
    }
    let v = paragraphs(&d, &RgbaFrame::new(90, 30, 1., vec![125; 10800]).unwrap());
    assert_eq!(v[0].source, "中文段落");
    assert_eq!(v[0].fg, Color::rgb(0, 0, 0));
}

#[test]
fn columns_and_retina() {
    use crate::{OcrLine, OcrQuad};
    let mut d = OcrDocument::default();
    for (x, y) in [(0., 0.), (40., 0.), (0., 12.), (0., 40.)] {
        d.lines.push(OcrLine {
            text: "a".into(),
            quad: OcrQuad::from_rect(RectF::new(x, y, 25., 10.)),
            confidence: 1.,
            words: vec![],
        })
    }
    let v = paragraphs(&d, &RgbaFrame::new(140, 100, 2., vec![0; 56000]).unwrap());
    assert_eq!(v.len(), 3);
    assert_eq!(v[0].source, "a a");
    assert_eq!(v[0].fg, Color::WHITE)
}
