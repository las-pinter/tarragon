//! Noticing that the user drags tiles, so the app can drag their files out.
//!
//! The tiles do not sense drags in egui. A tile that does would take the drag
//! from the scroll area, and a finger or a pen could no longer pan the grid.
//! It would also start a drag after a long press that never moved.

use std::path::PathBuf;

use egui::{Key, Ui};

use super::Gallery;
use crate::grid::CellClick;

/// The files of a drag that the user began on a tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragRequest {
    /// The file of the tile under the press.
    pub tile: PathBuf,
    /// Every dragged file, in the order the grid shows them.
    pub paths: Vec<PathBuf>,
}

impl Gallery {
    /// Return the drag the user began, once, then none.
    pub fn take_drag_request(&mut self) -> Option<DragRequest> {
        self.drag_request.take()
    }

    /// Follow a press on a tile until it becomes a drag or ends.
    ///
    /// `press` is the tile that got the primary button this frame, if any. The
    /// press becomes a drag once the pointer is too far away for a click.
    pub(super) fn follow_press(&mut self, ui: &Ui, press: Option<CellClick>) {
        // An empty grid does not follow the press, so an old one may be left.
        if ui.input(|input| input.pointer.primary_pressed()) {
            self.pressed_tile = None;
        }
        if let Some(press) = press {
            self.pressed_tile = self.items.get(press.index).map(|item| item.path.clone());
        }
        if self.pressed_tile.is_none() {
            return;
        }
        let reach = ui
            .ctx()
            .options(|options| options.input_options.max_click_dist);
        let (over, moved) = ui.input(|input| {
            let pointer = &input.pointer;
            let over =
                !pointer.primary_down() || input.any_touches() || input.key_pressed(Key::Escape);
            let moved = pointer
                .press_origin()
                .zip(pointer.latest_pos())
                .is_some_and(|(from, to)| from.distance(to) > reach);
            (over, moved)
        });
        if over {
            self.pressed_tile = None;
        } else if moved && let Some(tile) = self.pressed_tile.take() {
            self.start_drag(tile);
        }
    }

    /// Queue a drag of `tile`. A selected tile takes the whole selection with
    /// it. Another tile becomes the selection first.
    fn start_drag(&mut self, tile: PathBuf) {
        // The list may have changed since the press.
        let Some(&index) = self.index.get(&tile) else {
            return;
        };
        if !self.visible.contains(&index) {
            return;
        }
        if !self.selection.contains(index) {
            self.selection.select_only(index);
            self.sync_selection_revision();
        }
        self.drag_request = Some(DragRequest {
            tile,
            paths: self.selected_paths(),
        });
    }
}
