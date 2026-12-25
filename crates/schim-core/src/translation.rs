use crate::{ColorRgba as Color, OcrDocument, RectF, RgbaFrame};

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
    for line in &doc.lines {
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
                && ((a.x - r.x).abs() < h || (a.right() - r.right()).abs() < h)
        }) {
            b.rect = b.rect.union(r);
            b.source.push(' ');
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
    let mut best = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let c = pixel(x, y);
            let diff = (light(c) - l).abs();
            if diff > best {
                best = diff;
                b.fg = c
            }
        }
    }
    if best < 120 {
        b.fg = if l > 130 {
            Color::rgb(0, 0, 0)
        } else {
            Color::WHITE
        }
    }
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
