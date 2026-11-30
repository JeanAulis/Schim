//! Shared vector annotation construction, drag updating, OCR recognition, and native IME helpers.

use schim_core::{
    AnnotationNode, ArrowStyle, ColorRgba, FilterRegion, NodeId, OcrDocument, OcrLine, OcrQuad,
    OcrWord, PointF, RectF, SchimDocument, StrokeFillStyle, StrokePoint, TextStyle, ToolKind,
};
use schim_pal::macos::{MacVisionOcr, NativeImeSession};
use schim_pal::{OcrHints, OcrProvider};
use winit::window::Window;

pub struct ActiveImeEdit {
    pub editing_node_id: Option<NodeId>,
    pub origin_doc: PointF,
    pub style: TextStyle,
    pub session: NativeImeSession,
}

pub fn create_initial_node(
    tool: ToolKind,
    anchor: PointF,
    color: ColorRgba,
    stroke_width: f32,
) -> AnnotationNode {
    match tool {
        ToolKind::Rect => AnnotationNode::Rect {
            id: 0,
            bounds: RectF::new(anchor.x, anchor.y, 0.0, 0.0),
            style: StrokeFillStyle {
                stroke_color: color,
                stroke_width,
                fill_color: None,
            },
            radius: 4.0,
        },
        ToolKind::Ellipse => AnnotationNode::Ellipse {
            id: 0,
            bounds: RectF::new(anchor.x, anchor.y, 0.0, 0.0),
            style: StrokeFillStyle {
                stroke_color: color,
                stroke_width,
                fill_color: None,
            },
        },
        ToolKind::Arrow => AnnotationNode::Arrow {
            id: 0,
            start: anchor,
            end: anchor,
            ctrl: None,
            style: ArrowStyle {
                color,
                stroke_width,
                head_size: (stroke_width * 3.5).max(12.0),
            },
        },
        ToolKind::Pen => AnnotationNode::Pen {
            id: 0,
            points: vec![StrokePoint::new(anchor.x, anchor.y, 1.0)],
            width: stroke_width,
            color,
        },
        ToolKind::Highlighter => AnnotationNode::Highlighter {
            id: 0,
            points: vec![anchor],
            width: (stroke_width * 5.0).max(16.0),
            color: color.with_alpha(96),
        },
        ToolKind::Mosaic => AnnotationNode::Mosaic {
            id: 0,
            region: FilterRegion::Rect(RectF::new(anchor.x, anchor.y, 0.0, 0.0)),
            block_size: 10,
        },
        ToolKind::Blur => AnnotationNode::Blur {
            id: 0,
            region: FilterRegion::Rect(RectF::new(anchor.x, anchor.y, 0.0, 0.0)),
            sigma: 8.0,
        },
        ToolKind::Select | ToolKind::StepCounter | ToolKind::Text => unreachable!(),
    }
}

pub fn update_drawing_node(node: &mut AnnotationNode, anchor: PointF, pt: PointF) {
    match node {
        AnnotationNode::Rect { bounds, .. }
        | AnnotationNode::Ellipse { bounds, .. }
        | AnnotationNode::Mosaic {
            region: FilterRegion::Rect(bounds),
            ..
        }
        | AnnotationNode::Blur {
            region: FilterRegion::Rect(bounds),
            ..
        } => {
            *bounds = RectF::from_points(anchor, pt);
        }
        AnnotationNode::Arrow { end, .. } => {
            *end = pt;
        }
        AnnotationNode::Pen { points, .. } => {
            if points
                .last()
                .map(|last| last.point().distance_to(pt) >= 1.5)
                .unwrap_or(true)
            {
                points.push(StrokePoint::new(pt.x, pt.y, 1.0));
            }
        }
        AnnotationNode::Highlighter { points, .. } => {
            if points
                .last()
                .map(|last| last.distance_to(pt) >= 2.0)
                .unwrap_or(true)
            {
                points.push(pt);
            }
        }
        _ => {}
    }
}

pub fn open_ime_overlay(
    window: &Window,
    view_rect: RectF,
    editing_node_id: Option<NodeId>,
    origin_doc: PointF,
    initial_text: &str,
    doc_style: TextStyle,
    view_font_size: f32,
) -> Option<ActiveImeEdit> {
    let mut overlay_style = doc_style.clone();
    overlay_style.font_size = view_font_size.max(10.0);
    match NativeImeSession::attach(window, view_rect, initial_text, &overlay_style) {
        Ok(session) => Some(ActiveImeEdit {
            editing_node_id,
            origin_doc,
            style: doc_style,
            session,
        }),
        Err(e) => {
            tracing::error!(error = %e, "failed to attach NSTextView IME session");
            None
        }
    }
}

pub fn commit_ime_edit(ime: ActiveImeEdit, doc: &mut SchimDocument) {
    let committed = ime.session.finish_and_detach();
    let trimmed = committed.trim_end_matches('\n').to_string();

    if let Some(node_id) = ime.editing_node_id {
        if trimmed.trim().is_empty() {
            doc.remove_node(node_id);
        } else if let Some(mut existing) = doc.get_node(node_id).cloned() {
            if let AnnotationNode::Text { content, font, .. } = &mut existing {
                *content = trimmed;
                *font = ime.style;
            }
            doc.update_node(node_id, existing);
        }
    } else if !trimmed.trim().is_empty() {
        doc.add_node(AnnotationNode::Text {
            id: 0,
            origin: ime.origin_doc,
            content: trimmed,
            font: ime.style,
            box_width: None,
        });
    }
}

/// Runs macOS Vision OCR on `doc`'s cropped region and maps quads into base-frame logical space.
pub fn recognize_doc_crop_ocr(doc: &mut SchimDocument) -> Result<OcrDocument, String> {
    let frame = doc.ensure_base_frame().map_err(|e| e.to_string())?;
    let cropped = frame.crop(doc.crop_rect).map_err(|e| e.to_string())?;
    let mut ocr_doc = MacVisionOcr::new()
        .recognize(&cropped, &OcrHints::default())
        .map_err(|e| e.to_string())?;

    let crop_logical = doc.crop_logical_rect();
    offset_ocr_doc(&mut ocr_doc, crop_logical.x, crop_logical.y);
    Ok(ocr_doc)
}

fn offset_ocr_doc(doc: &mut OcrDocument, dx: f32, dy: f32) {
    for line in &mut doc.lines {
        offset_line(line, dx, dy);
    }
}

fn offset_line(line: &mut OcrLine, dx: f32, dy: f32) {
    line.quad = offset_quad(line.quad, dx, dy);
    for word in &mut line.words {
        offset_word(word, dx, dy);
    }
}

fn offset_word(word: &mut OcrWord, dx: f32, dy: f32) {
    word.quad = offset_quad(word.quad, dx, dy);
}

fn offset_quad(q: OcrQuad, dx: f32, dy: f32) -> OcrQuad {
    OcrQuad {
        top_left: q.top_left.offset(dx, dy),
        top_right: q.top_right.offset(dx, dy),
        bottom_right: q.bottom_right.offset(dx, dy),
        bottom_left: q.bottom_left.offset(dx, dy),
    }
}
