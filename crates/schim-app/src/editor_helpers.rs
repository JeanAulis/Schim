//! Shared vector annotation construction, drag updating, OCR recognition, and native IME helpers.

use schim_core::{
    AnnotationNode, ColorRgba, NodeId, OcrDocument, PointF, RectF, SchimDocument, TextStyle,
    ToolKind,
};
use schim_pal::platform::PlatformImeSession;
use schim_pal::{OcrHints, OcrProvider};
use winit::window::Window;

pub struct ActiveImeEdit {
    pub editing_node_id: Option<NodeId>,
    pub origin_doc: PointF,
    pub style: TextStyle,
    pub session: PlatformImeSession,
}

pub fn create_initial_node(
    tool: ToolKind,
    anchor: PointF,
    color: ColorRgba,
    stroke_width: f32,
) -> AnnotationNode {
    AnnotationNode::new_interactive(tool, anchor, color, stroke_width)
}

pub fn update_drawing_node(node: &mut AnnotationNode, anchor: PointF, pt: PointF) {
    node.update_interactive_drag(anchor, pt);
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
    match PlatformImeSession::attach(window, view_rect, initial_text, &overlay_style) {
        Ok(session) => Some(ActiveImeEdit {
            editing_node_id,
            origin_doc,
            style: doc_style,
            session,
        }),
        Err(e) => {
            tracing::error!(error = %e, "failed to attach native IME overlay session");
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

/// Runs OCR (in the `--ocr-worker` child process) on `doc`'s cropped region and maps quads
/// into base-frame logical space.
pub fn recognize_doc_crop_ocr(
    doc: &mut SchimDocument,
    accurate: bool,
) -> Result<OcrDocument, String> {
    let frame = doc.ensure_base_frame().map_err(|e| e.to_string())?;
    let cropped = frame.crop(doc.crop_rect).map_err(|e| e.to_string())?;
    let hints = OcrHints {
        accurate,
        ..Default::default()
    };
    let mut ocr_doc = crate::ocr_worker::provider()
        .recognize(&cropped, &hints)
        .map_err(|e| e.to_string())?;

    let crop_logical = doc.crop_logical_rect();
    ocr_doc.translate(crop_logical.x, crop_logical.y);
    Ok(ocr_doc)
}
