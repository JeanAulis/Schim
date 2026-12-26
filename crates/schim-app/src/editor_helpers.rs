//! Shared vector annotation construction, drag updating, and native IME helpers.

use schim_core::{
    AnnotationNode, ColorRgba, FilterMode, NodeId, PointF, RectF, SchimDocument, TextStyle,
    ToolKind,
};
use schim_pal::platform::PlatformImeSession;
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
    filter_mode: FilterMode,
) -> AnnotationNode {
    AnnotationNode::new_interactive(tool, anchor, color, stroke_width, filter_mode)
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

/// A watermark stays an editable annotation, so it follows the same crop, undo,
/// pin, clipboard and file export paths as other labels.
pub fn watermark(crop: RectF, color: ColorRgba) -> (PointF, TextStyle) {
    let size = (crop.width / 10.).min(crop.height / 4.).clamp(10., 36.);
    let x = (crop.width - size * 6. - 12.).max(0.);
    let y = (crop.height - size * 1.6 - 12.).max(0.);
    (
        PointF::new(crop.x + x, crop.y + y),
        TextStyle {
            font_size: size,
            color: color.with_alpha(112),
            bold: true,
            ..TextStyle::default()
        },
    )
}

#[test]
fn watermark_is_translucent_and_inside_offset_crop() {
    for width in [20., 300., 1200.] {
        let crop = RectF::new(200., 130., width, 100.);
        let (pt, font) = watermark(crop, ColorRgba::RED);
        assert!(crop.contains(pt));
        assert!((1..255).contains(&font.color.a));
    }
}
