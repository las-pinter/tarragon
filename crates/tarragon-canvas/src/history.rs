//! The open canvas and its session undo history.

use std::collections::VecDeque;

use crate::model::Canvas;

/// An open canvas together with its undo and redo history.
///
/// Every edit stores the canvas as it was before the change, so an undo is a
/// whole-document restore. The history holds at most [`Self::UNDO_LIMIT`]
/// steps and lives only in memory: opening another canvas drops it.
#[derive(Clone, Debug)]
pub struct Document {
    canvas: Canvas,
    undo: VecDeque<Canvas>,
    redo: Vec<Canvas>,
    revision: u64,
}

impl Document {
    /// The most undo steps kept.
    pub const UNDO_LIMIT: usize = 100;

    /// Open `canvas` with an empty history.
    #[must_use]
    pub fn new(canvas: Canvas) -> Self {
        Self {
            canvas,
            undo: VecDeque::new(),
            redo: Vec::new(),
            revision: 0,
        }
    }

    /// The canvas as it stands.
    #[must_use]
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// The number of changes applied since the canvas opened.
    ///
    /// Every successful [`Self::edit`], [`Self::undo`], [`Self::redo`], and
    /// [`Self::change_without_history`] moves it forward, so a caller that
    /// derives data from the canvas can rebuild only when the number changes.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Apply `edit` as one undo step.
    ///
    /// The canvas before the edit is stored, the oldest step falls off above
    /// [`Self::UNDO_LIMIT`], and the redo list is cleared.
    pub fn edit(&mut self, edit: impl FnOnce(&mut Canvas)) {
        self.revision += 1;
        self.undo.push_back(self.canvas.clone());
        if self.undo.len() > Self::UNDO_LIMIT {
            self.undo.pop_front();
        }
        self.redo.clear();
        edit(&mut self.canvas);
    }

    /// Change the canvas without an undo step, for a derived change such as a
    /// download settling an item's size. The revision moves so a caller
    /// rebuilds its rows; the undo and redo lists stay as they are.
    pub fn change_without_history(&mut self, change: impl FnOnce(&mut Canvas)) {
        self.revision += 1;
        change(&mut self.canvas);
    }

    /// Undo one step. Returns false when the history is empty.
    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop_back() else {
            return false;
        };
        self.revision += 1;
        self.redo
            .push(std::mem::replace(&mut self.canvas, previous));
        true
    }

    /// Redo one step. Returns false when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.revision += 1;
        self.undo
            .push_back(std::mem::replace(&mut self.canvas, next));
        true
    }

    /// Whether [`Self::undo`] has a step to take.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether [`Self::redo`] has a step to take.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests;
