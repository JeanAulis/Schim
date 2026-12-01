//! OCR document model, smart paragraph merging, and Live-Text quad hit-testing.

use serde::{Deserialize, Serialize};

use crate::geometry::{PointF, RectF};

/// Oriented bounding quadrilateral in document-local logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OcrQuad {
    pub top_left: PointF,
    pub top_right: PointF,
    pub bottom_right: PointF,
    pub bottom_left: PointF,
}

impl OcrQuad {
    pub fn from_rect(r: RectF) -> Self {
        let r = r.normalized();
        Self {
            top_left: PointF::new(r.x, r.y),
            top_right: PointF::new(r.right(), r.y),
            bottom_right: PointF::new(r.right(), r.bottom()),
            bottom_left: PointF::new(r.x, r.bottom()),
        }
    }

    pub fn bounding_rect(&self) -> RectF {
        let min_x = self
            .top_left
            .x
            .min(self.top_right.x)
            .min(self.bottom_right.x)
            .min(self.bottom_left.x);
        let max_x = self
            .top_left
            .x
            .max(self.top_right.x)
            .max(self.bottom_right.x)
            .max(self.bottom_left.x);
        let min_y = self
            .top_left
            .y
            .min(self.top_right.y)
            .min(self.bottom_right.y)
            .min(self.bottom_left.y);
        let max_y = self
            .top_left
            .y
            .max(self.top_right.y)
            .max(self.bottom_right.y)
            .max(self.bottom_left.y);
        RectF::new(min_x, min_y, max_x - min_x, max_y - min_y)
    }

    pub fn contains(&self, pt: PointF) -> bool {
        let pts = [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ];
        let mut sign = 0i8;
        for i in 0..4 {
            let a = pts[i];
            let b = pts[(i + 1) % 4];
            let cross = (b.x - a.x) * (pt.y - a.y) - (b.y - a.y) * (pt.x - a.x);
            if cross.abs() > 1e-4 {
                let s = if cross > 0.0 { 1 } else { -1 };
                if sign == 0 {
                    sign = s;
                } else if sign != s {
                    return false;
                }
            }
        }
        true
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self {
            top_left: self.top_left.offset(dx, dy),
            top_right: self.top_right.offset(dx, dy),
            bottom_right: self.bottom_right.offset(dx, dy),
            bottom_left: self.bottom_left.offset(dx, dy),
        }
    }
}

/// Recognized token or word span inside a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrWord {
    pub text: String,
    pub quad: OcrQuad,
}

impl OcrWord {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.quad = self.quad.offset(dx, dy);
    }
}

/// Recognized line of text with confidence and optional word breakdown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    pub text: String,
    pub quad: OcrQuad,
    pub confidence: f32,
    pub words: Vec<OcrWord>,
}

impl OcrLine {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.quad = self.quad.offset(dx, dy);
        for word in &mut self.words {
            word.translate(dx, dy);
        }
    }
}

/// Structured OCR output attached to a screenshot or pin document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OcrDocument {
    pub lines: Vec<OcrLine>,
    pub language_tags: Vec<String>,
}

impl OcrDocument {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        for line in &mut self.lines {
            line.translate(dx, dy);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn hit_test_point(&self, pt: PointF) -> Option<usize> {
        self.lines.iter().position(|line| {
            line.quad.contains(pt) || line.quad.bounding_rect().expanded(2.0).contains(pt)
        })
    }

    /// Smartly merges recognized lines into natural paragraphs based on vertical gaps and left margins.
    pub fn merged_text(&self) -> String {
        if self.lines.is_empty() {
            return String::new();
        }
        let mut sorted: Vec<&OcrLine> = self.lines.iter().collect();
        sorted.sort_by(|a, b| {
            let ra = a.quad.bounding_rect();
            let rb = b.quad.bounding_rect();
            ra.y.total_cmp(&rb.y).then_with(|| ra.x.total_cmp(&rb.x))
        });

        let mut out = String::new();
        let mut prev_rect: Option<RectF> = None;

        for line in sorted {
            let text = line.text.trim();
            if text.is_empty() {
                continue;
            }
            let r = line.quad.bounding_rect();
            if let Some(prev) = prev_rect {
                let line_h = prev.height.max(r.height).max(8.0);
                let vertical_gap = r.y - prev.bottom();
                let same_visual_row = (r.center().y - prev.center().y).abs() < line_h * 0.45;
                if same_visual_row {
                    out.push(' ');
                } else if vertical_gap > line_h * 0.75 {
                    out.push_str("\n\n");
                } else {
                    out.push('\n');
                }
            }
            out.push_str(text);
            prev_rect = Some(r);
        }
        out
    }

    /// Computes selected text and highlight rectangles for a Live-Text drag range `(start -> end)`.
    pub fn extract_selection(&self, start: PointF, end: PointF) -> (String, Vec<RectF>) {
        let sel_box = RectF::from_points(start, end).expanded(2.0);
        let mut hits: Vec<&OcrLine> = self
            .lines
            .iter()
            .filter(|line| {
                let r = line.quad.bounding_rect();
                rects_overlap(r, sel_box)
            })
            .collect();

        hits.sort_by(|a, b| {
            let ra = a.quad.bounding_rect();
            let rb = b.quad.bounding_rect();
            ra.y.total_cmp(&rb.y).then_with(|| ra.x.total_cmp(&rb.x))
        });

        let mut text_parts = Vec::new();
        let mut highlight_rects = Vec::new();

        for line in hits {
            if !line.words.is_empty() {
                let mut chosen = Vec::new();
                for word in &line.words {
                    let wr = word.quad.bounding_rect();
                    if rects_overlap(wr, sel_box) {
                        chosen.push(word.text.as_str());
                        highlight_rects.push(wr);
                    }
                }
                if !chosen.is_empty() {
                    text_parts.push(chosen.join(" "));
                    continue;
                }
            }
            text_parts.push(line.text.trim().to_string());
            highlight_rects.push(line.quad.bounding_rect());
        }

        (text_parts.join("\n"), highlight_rects)
    }
}

fn rects_overlap(a: RectF, b: RectF) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ocr_document_merges_paragraphs_and_selects_regions() {
        let doc = OcrDocument {
            lines: vec![
                OcrLine {
                    text: "第一行标题".into(),
                    quad: OcrQuad::from_rect(RectF::new(10.0, 10.0, 100.0, 20.0)),
                    confidence: 0.99,
                    words: vec![],
                },
                OcrLine {
                    text: "紧接第二行".into(),
                    quad: OcrQuad::from_rect(RectF::new(10.0, 34.0, 100.0, 20.0)),
                    confidence: 0.98,
                    words: vec![],
                },
                OcrLine {
                    text: "新段落内容".into(),
                    quad: OcrQuad::from_rect(RectF::new(10.0, 90.0, 100.0, 20.0)),
                    confidence: 0.97,
                    words: vec![],
                },
            ],
            language_tags: vec!["zh-Hans".into()],
        };
        assert_eq!(doc.merged_text(), "第一行标题\n紧接第二行\n\n新段落内容");

        let (sel_txt, rects) =
            doc.extract_selection(PointF::new(15.0, 12.0), PointF::new(60.0, 40.0));
        assert_eq!(sel_txt, "第一行标题\n紧接第二行");
        assert_eq!(rects.len(), 2);
    }
}
