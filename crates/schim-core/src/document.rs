//! Unified non-destructive document model shared by capture editing and pin re-editing.

use std::sync::Arc;

use crate::CoreError;
use crate::annotation::{AnnotationNode, NodeId};
use crate::color::ColorRgba;
use crate::frame::{BaseFrameStore, RgbaFrame};
use crate::geometry::{PhysicalRect, PointF, RectF};
use crate::history::{DocOp, HistoryStack};
use crate::ocr::OcrDocument;

pub type DocId = u64;

/// Unified document backing both screenshot capture editing and pin windows.
#[derive(Debug, Clone)]
pub struct SchimDocument {
    pub id: DocId,
    pub base_frame: BaseFrameStore,
    pub crop_rect: PhysicalRect,
    pub annotations: Vec<AnnotationNode>,
    pub translation: Vec<crate::translation::Block>,
    pub selected_node: Option<NodeId>,
    pub history: HistoryStack,
    pub ocr_cache: Option<Arc<OcrDocument>>,
    next_node_id: NodeId,
    next_step_index: u32,
}

impl SchimDocument {
    pub fn new(id: DocId, frame: Arc<RgbaFrame>, crop_rect: PhysicalRect) -> Self {
        let clamped = crop_rect.clamp_to_bounds(frame.width, frame.height);
        Self {
            id,
            base_frame: BaseFrameStore::from_active(frame),
            crop_rect: clamped,
            annotations: Vec::new(),
            translation: Vec::new(),
            selected_node: None,
            history: HistoryStack::new(),
            ocr_cache: None,
            next_node_id: 1,
            next_step_index: 1,
        }
    }

    pub fn allocate_node_id(&mut self) -> NodeId {
        let id = self.next_node_id;
        self.next_node_id += 1;
        id
    }

    pub fn crop_logical_rect(&self) -> RectF {
        self.crop_rect.to_logical(self.base_frame.scale_factor())
    }

    pub fn set_crop_rect_recorded(&mut self, rect: PhysicalRect) {
        let (w, h) = self.base_frame.dimensions();
        let clamped = rect.clamp_to_bounds(w, h);
        if clamped != self.crop_rect {
            let before = self.crop_rect;
            self.crop_rect = clamped;
            self.history.push_applied(DocOp::SetCropRect {
                before,
                after: clamped,
            });
        }
    }

    pub fn add_node(&mut self, mut node: AnnotationNode) -> NodeId {
        let id = self.allocate_node_id();
        node.set_id(id);
        if let AnnotationNode::StepCounter { index, .. } = &mut node {
            if *index == 0 {
                *index = self.next_step_index;
            }
            self.next_step_index = (*index + 1).max(self.next_step_index);
        }
        let index = self.annotations.len();
        self.annotations.push(node.clone());
        self.selected_node = Some(id);
        self.history.push_applied(DocOp::AddNode { index, node });
        id
    }

    pub fn get_node(&self, id: NodeId) -> Option<&AnnotationNode> {
        self.annotations.iter().find(|n| n.id() == id)
    }

    pub fn get_node_mut(&mut self, id: NodeId) -> Option<&mut AnnotationNode> {
        self.annotations.iter_mut().find(|n| n.id() == id)
    }

    /// Records an edit whose final state is already stored in `self.annotations`.
    pub fn commit_node_edit(&mut self, id: NodeId, before: AnnotationNode) {
        if let Some((index, after)) = self
            .annotations
            .iter()
            .enumerate()
            .find(|(_, n)| n.id() == id)
            && *after != before
        {
            self.history.push_applied(DocOp::ReplaceNode {
                index,
                before,
                after: after.clone(),
            });
        }
    }

    pub fn update_node(&mut self, id: NodeId, new_node: AnnotationNode) -> bool {
        if let Some((index, slot)) = self
            .annotations
            .iter_mut()
            .enumerate()
            .find(|(_, n)| n.id() == id)
        {
            let before = slot.clone();
            if before != new_node {
                *slot = new_node.clone();
                self.history.push_applied(DocOp::ReplaceNode {
                    index,
                    before,
                    after: new_node,
                });
            }
            true
        } else {
            false
        }
    }

    pub fn remove_node(&mut self, id: NodeId) -> Option<AnnotationNode> {
        let index = self.annotations.iter().position(|n| n.id() == id)?;
        let node = self.annotations.remove(index);
        if self.selected_node == Some(id) {
            self.selected_node = None;
        }
        self.history.push_applied(DocOp::RemoveNode {
            index,
            node: node.clone(),
        });
        self.recompute_next_step_index();
        Some(node)
    }

    pub fn set_selected_color(&mut self, color: ColorRgba) -> bool {
        let Some(id) = self.selected_node else {
            return false;
        };
        let Some(before) = self.get_node(id).cloned() else {
            return false;
        };
        if let Some(node) = self.get_node_mut(id) {
            node.set_color(color);
        }
        self.commit_node_edit(id, before);
        true
    }

    pub fn set_selected_stroke_width(&mut self, width: f32) -> bool {
        let Some(id) = self.selected_node else {
            return false;
        };
        let Some(before) = self.get_node(id).cloned() else {
            return false;
        };
        if let Some(node) = self.get_node_mut(id) {
            node.set_stroke_width(width);
        }
        self.commit_node_edit(id, before);
        true
    }

    pub fn select_at(&mut self, pt: PointF, tolerance: f32) -> Option<NodeId> {
        let found = self
            .annotations
            .iter()
            .rev()
            .find(|n| n.hit_test_node(pt, tolerance))
            .map(|n| n.id());
        self.selected_node = found;
        found
    }

    pub fn undo(&mut self) -> bool {
        let changed = self
            .history
            .undo(&mut self.annotations, &mut self.crop_rect);
        if changed {
            if let Some(sel) = self.selected_node
                && self.get_node(sel).is_none()
            {
                self.selected_node = None;
            }
            self.recompute_next_step_index();
        }
        changed
    }

    pub fn redo(&mut self) -> bool {
        let changed = self
            .history
            .redo(&mut self.annotations, &mut self.crop_rect);
        if changed {
            self.recompute_next_step_index();
        }
        changed
    }

    pub fn next_step_index(&self) -> u32 {
        self.next_step_index
    }

    pub fn compress_base_frame(&mut self) -> Result<usize, CoreError> {
        self.base_frame.compress_to_cpu()
    }

    pub fn ensure_base_frame(&mut self) -> Result<Arc<RgbaFrame>, CoreError> {
        self.base_frame.ensure_active()
    }

    fn recompute_next_step_index(&mut self) {
        let max_step = self
            .annotations
            .iter()
            .filter_map(|n| match n {
                AnnotationNode::StepCounter { index, .. } => Some(*index),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        self.next_step_index = max_step + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotation::StrokeFillStyle;

    #[test]
    fn document_supports_non_destructive_edit_undo_redo_and_compression() {
        let frame = Arc::new(RgbaFrame::new(400, 300, 2.0, vec![200; 400 * 300 * 4]).unwrap());
        let mut doc = SchimDocument::new(1, frame, PhysicalRect::new(20, 20, 200, 160));

        let id1 = doc.add_node(AnnotationNode::Rect {
            id: 0,
            bounds: RectF::new(15.0, 15.0, 50.0, 40.0),
            style: StrokeFillStyle {
                stroke_color: ColorRgba::RED,
                stroke_width: 2.0,
                fill_color: None,
            },
            radius: 0.0,
        });
        let id2 = doc.add_node(AnnotationNode::StepCounter {
            id: 0,
            center: PointF::new(40.0, 40.0),
            index: 0,
            radius: 12.0,
            color: ColorRgba::RED,
        });
        assert_eq!(doc.annotations.len(), 2);
        assert_eq!(doc.next_step_index(), 2);

        assert!(doc.set_selected_color(ColorRgba::BLUE));
        assert!(doc.undo());
        match doc.get_node(id2).unwrap() {
            AnnotationNode::StepCounter { color, .. } => assert_eq!(*color, ColorRgba::RED),
            _ => unreachable!(),
        }
        assert!(doc.redo());
        match doc.get_node(id2).unwrap() {
            AnnotationNode::StepCounter { color, .. } => assert_eq!(*color, ColorRgba::BLUE),
            _ => unreachable!(),
        }

        // Compress dormant pin and restore for secondary re-edit
        doc.compress_base_frame().unwrap();
        assert!(doc.base_frame.is_compressed());
        doc.ensure_base_frame().unwrap();
        assert!(!doc.base_frame.is_compressed());

        assert_eq!(doc.select_at(PointF::new(15.0, 30.0), 4.0), Some(id1));
        doc.remove_node(id1);
        assert_eq!(doc.annotations.len(), 1);
        assert!(doc.undo());
        assert_eq!(doc.annotations.len(), 2);
    }
}
