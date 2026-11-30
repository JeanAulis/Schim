//! Incremental command-based Undo/Redo history stack for SchimDocument.

use crate::annotation::AnnotationNode;
use crate::geometry::PhysicalRect;

/// Reversible document mutation operation.
#[derive(Debug, Clone, PartialEq)]
pub enum DocOp {
    AddNode {
        index: usize,
        node: AnnotationNode,
    },
    RemoveNode {
        index: usize,
        node: AnnotationNode,
    },
    ReplaceNode {
        index: usize,
        before: AnnotationNode,
        after: AnnotationNode,
    },
    SetCropRect {
        before: PhysicalRect,
        after: PhysicalRect,
    },
}

/// Bounded undo/redo stack for non-destructive document edits.
#[derive(Debug, Clone, Default)]
pub struct HistoryStack {
    undo_stack: Vec<DocOp>,
    redo_stack: Vec<DocOp>,
}

impl HistoryStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_applied(&mut self, op: DocOp) {
        self.undo_stack.push(op);
        self.redo_stack.clear();
        const MAX_HISTORY: usize = 200;
        if self.undo_stack.len() > MAX_HISTORY {
            self.undo_stack.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(
        &mut self,
        annotations: &mut Vec<AnnotationNode>,
        crop_rect: &mut PhysicalRect,
    ) -> bool {
        let Some(op) = self.undo_stack.pop() else {
            return false;
        };
        match &op {
            DocOp::AddNode { index, .. } => {
                if *index < annotations.len() {
                    annotations.remove(*index);
                }
            }
            DocOp::RemoveNode { index, node } => {
                let idx = (*index).min(annotations.len());
                annotations.insert(idx, node.clone());
            }
            DocOp::ReplaceNode { index, before, .. } => {
                if let Some(slot) = annotations.get_mut(*index) {
                    *slot = before.clone();
                }
            }
            DocOp::SetCropRect { before, .. } => {
                *crop_rect = *before;
            }
        }
        self.redo_stack.push(op);
        true
    }

    pub fn redo(
        &mut self,
        annotations: &mut Vec<AnnotationNode>,
        crop_rect: &mut PhysicalRect,
    ) -> bool {
        let Some(op) = self.redo_stack.pop() else {
            return false;
        };
        match &op {
            DocOp::AddNode { index, node } => {
                let idx = (*index).min(annotations.len());
                annotations.insert(idx, node.clone());
            }
            DocOp::RemoveNode { index, .. } => {
                if *index < annotations.len() {
                    annotations.remove(*index);
                }
            }
            DocOp::ReplaceNode { index, after, .. } => {
                if let Some(slot) = annotations.get_mut(*index) {
                    *slot = after.clone();
                }
            }
            DocOp::SetCropRect { after, .. } => {
                *crop_rect = *after;
            }
        }
        self.undo_stack.push(op);
        true
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }
}
