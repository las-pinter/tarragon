//! The canvas selection actions: front and back, flip, lock, delete,
//! duplicate, undo, redo, and crop.

use tarragon_canvas::{Crop, ItemKind, clamp_crop};
use tarragon_ui::canvas::SelectionAction;

use super::App;

/// The offset a duplicate takes from its original, in scene points.
const DUPLICATE_OFFSET: f32 = 20.0;

/// Whether two crop windows match within a tiny tolerance, so a drag that
/// finds the stored window again adds no undo step.
fn same_crop(a: Crop, b: Crop) -> bool {
    const EPSILON: f32 = 1e-3;
    (a.x - b.x).abs() <= EPSILON
        && (a.y - b.y).abs() <= EPSILON
        && (a.width - b.width).abs() <= EPSILON
        && (a.height - b.height).abs() <= EPSILON
}

impl App {
    /// Set one image's crop window, display only, as one undo step.
    pub(super) fn apply_crop(&mut self, item: usize, crop: Crop) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let Some(target) = open.document.canvas().items.get(item) else {
            return;
        };
        if !matches!(target.kind, ItemKind::Image { .. }) || target.locked {
            return;
        }
        let crop = clamp_crop(crop);
        if target
            .transform
            .crop
            .is_some_and(|stored| same_crop(stored, crop))
        {
            return;
        }
        open.document.edit(|canvas| {
            if let Some(target) = canvas.items.get_mut(item) {
                target.transform.crop = Some(crop);
            }
        });
        self.mark_canvas_edit();
    }

    /// Apply a toolbar or shortcut action to the selection. A stale index is
    /// dropped first; each action is one undo step and saves with the next
    /// autosave.
    pub(super) fn apply_selection_action(&mut self, action: SelectionAction) {
        let len = self
            .canvas
            .as_ref()
            .map_or(0, |open| open.document.canvas().items.len());
        self.canvas_selection.retain(|&item| item < len);
        if self.canvas_selection.is_empty() {
            return;
        }
        match action {
            SelectionAction::BringFront => self.reorder_selection(true),
            SelectionAction::SendBack => self.reorder_selection(false),
            SelectionAction::FlipH => self.flip_selection(true),
            SelectionAction::FlipV => self.flip_selection(false),
            SelectionAction::ToggleLock => self.toggle_lock(),
            SelectionAction::Delete => self.delete_selection(),
            SelectionAction::Duplicate => self.duplicate_selection(),
        }
    }

    /// Move the selected items to the top or the bottom of the z order, then
    /// select them at their new indices. An order that does not change records
    /// no undo step and no save.
    fn reorder_selection(&mut self, front: bool) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let selected = self.canvas_selection.clone();
        let len = open.document.canvas().items.len();
        let selected: Vec<usize> = selected.into_iter().filter(|&index| index < len).collect();
        let count = selected.len();
        if count == 0 {
            return;
        }
        let rest = || (0..len).filter(|index| !selected.contains(index));
        let order: Vec<usize> = if front {
            rest().chain(selected.iter().copied()).collect()
        } else {
            selected.iter().copied().chain(rest()).collect()
        };
        if order.iter().copied().eq(0..len) {
            return;
        }
        open.document.edit(|canvas| {
            let mut slots: Vec<_> = std::mem::take(&mut canvas.items)
                .into_iter()
                .map(Some)
                .collect();
            canvas.items = order
                .iter()
                .filter_map(|&index| slots[index].take())
                .collect();
        });
        let base = if front { len - count } else { 0 };
        self.canvas_selection = (base..base + count).collect();
        self.mark_canvas_edit();
    }

    /// Flip the selected items, display only.
    fn flip_selection(&mut self, horizontal: bool) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let selected = self.canvas_selection.clone();
        open.document.edit(|canvas| {
            for index in &selected {
                if let Some(item) = canvas.items.get_mut(*index) {
                    if horizontal {
                        item.transform.flip_h = !item.transform.flip_h;
                    } else {
                        item.transform.flip_v = !item.transform.flip_v;
                    }
                }
            }
        });
        self.mark_canvas_edit();
    }

    /// Lock the selection when any item is unlocked, else unlock it.
    fn toggle_lock(&mut self) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let selected = self.canvas_selection.clone();
        let all_locked = selected.iter().all(|&index| {
            open.document
                .canvas()
                .items
                .get(index)
                .is_none_or(|item| item.locked)
        });
        open.document.edit(|canvas| {
            for index in &selected {
                if let Some(item) = canvas.items.get_mut(*index) {
                    item.locked = !all_locked;
                }
            }
        });
        self.mark_canvas_edit();
    }

    /// Remove the selected items and clear the selection.
    fn delete_selection(&mut self) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let selected = self.canvas_selection.clone();
        open.document.edit(|canvas| {
            for index in selected.iter().rev() {
                if *index < canvas.items.len() {
                    canvas.items.remove(*index);
                }
            }
        });
        self.canvas_selection.clear();
        self.mark_canvas_edit();
    }

    /// Copy the selected items with a small offset and select the copies.
    fn duplicate_selection(&mut self) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let selected = self.canvas_selection.clone();
        let len = open.document.canvas().items.len();
        let selected: Vec<usize> = selected.into_iter().filter(|&index| index < len).collect();
        if selected.is_empty() {
            return;
        }
        let mut made = 0;
        open.document.edit(|canvas| {
            let mut copies = Vec::with_capacity(selected.len());
            for index in &selected {
                if let Some(item) = canvas.items.get(*index).cloned() {
                    let mut copy = item;
                    copy.transform.pos[0] += DUPLICATE_OFFSET;
                    copy.transform.pos[1] += DUPLICATE_OFFSET;
                    copy.locked = false;
                    copies.push(copy);
                }
            }
            made = copies.len();
            canvas.items.extend(copies);
        });
        if made > 0 {
            self.canvas_selection = (len..len + made).collect();
        }
        self.mark_canvas_edit();
    }

    /// Undo one step and clear the selection.
    ///
    /// The selection holds item indices, which do not follow their items
    /// through a reorder, so an undo drops it rather than risk acting on the
    /// wrong items.
    pub(super) fn undo_canvas(&mut self) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        if open.document.undo() {
            self.canvas_selection.clear();
            self.mark_canvas_edit();
            self.refit_ready_links();
        }
    }

    /// Redo one step and clear the selection, as [`Self::undo_canvas`] does.
    pub(super) fn redo_canvas(&mut self) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        if open.document.redo() {
            self.canvas_selection.clear();
            self.mark_canvas_edit();
            self.refit_ready_links();
        }
    }
}

#[cfg(test)]
mod tests {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};
    use tarragon_ui::canvas::{SaveState, SelectionAction};

    use crate::app::preview_tests::Rig;

    /// An image item 100 x 80 with its left edge at `x`.
    fn image_item(x: f32) -> Item {
        Item {
            transform: Transform::new([x, 0.0], [100.0, 80.0]),
            locked: false,
            kind: ItemKind::Image {
                source: ImageSource::Path {
                    path: format!("/refs/{x}.png"),
                },
            },
        }
    }

    /// A rig whose open canvas holds `count` image items, one every 150.
    #[expect(
        clippy::cast_precision_loss,
        reason = "a test seeds a handful of items"
    )]
    fn rig_with_items(count: usize) -> Rig {
        let mut rig = Rig::new(&[], &[], 1);
        rig.app.create_canvas(&rig.ctx);
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items = (0..count)
                .map(|index| image_item(index as f32 * 150.0))
                .collect();
        });
        rig
    }

    /// The left edge of every item, in z order.
    fn positions(rig: &Rig) -> Vec<f32> {
        let canvas = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas();
        canvas
            .items
            .iter()
            .map(|item| item.transform.pos[0])
            .collect()
    }

    /// Whether each item is locked, in z order.
    fn locked(rig: &Rig) -> Vec<bool> {
        let canvas = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas();
        canvas.items.iter().map(|item| item.locked).collect()
    }

    #[test]
    fn deleting_the_selection_removes_it_in_one_step() {
        let mut rig = rig_with_items(3);
        rig.app.canvas_selection = vec![0, 2];

        rig.app.apply_selection_action(SelectionAction::Delete);

        assert_eq!(positions(&rig), [150.0]);
        assert_eq!(rig.app.canvas_selection.len(), 0);
        assert!(
            rig.app.canvas_autosave.is_pending(),
            "the autosave is armed"
        );
        assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);

        rig.app.undo_canvas();
        assert_eq!(positions(&rig), [0.0, 150.0, 300.0]);
        rig.app.redo_canvas();
        assert_eq!(positions(&rig), [150.0]);
    }

    #[test]
    fn duplicating_the_selection_selects_the_copies() {
        let mut rig = rig_with_items(1);
        rig.app.canvas_selection = vec![0];

        rig.app.apply_selection_action(SelectionAction::Duplicate);

        {
            let items = &rig
                .app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items;
            assert_eq!(items.len(), 2);
            assert_eq!(items[1].transform.pos, [20.0, 20.0]);
        }
        assert_eq!(rig.app.canvas_selection, vec![1]);

        rig.app.undo_canvas();
        assert!(rig.app.canvas_selection.is_empty(), "the copies are gone");
        assert_eq!(
            rig.app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items
                .len(),
            1
        );
    }

    #[test]
    fn the_front_and_back_actions_reorder_the_selection() {
        let mut rig = rig_with_items(3);
        rig.app.canvas_selection = vec![0, 1];
        rig.app.apply_selection_action(SelectionAction::BringFront);
        assert_eq!(positions(&rig), [300.0, 0.0, 150.0]);
        assert_eq!(rig.app.canvas_selection, vec![1, 2]);
        rig.app.undo_canvas();
        assert_eq!(positions(&rig), [0.0, 150.0, 300.0]);
        assert_eq!(
            rig.app.canvas_selection.len(),
            0,
            "an undo drops the index-based selection"
        );

        rig.app.canvas_selection = vec![1, 2];
        rig.app.apply_selection_action(SelectionAction::SendBack);
        assert_eq!(positions(&rig), [150.0, 300.0, 0.0]);
        assert_eq!(rig.app.canvas_selection, vec![0, 1]);
    }

    #[test]
    fn a_crop_is_one_display_only_step() {
        use tarragon_canvas::Crop;

        let mut rig = rig_with_items(1);
        rig.app.apply_crop(
            0,
            Crop {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            },
        );
        let crop = |rig: &Rig| {
            rig.app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items[0]
                .transform
                .crop
        };
        assert_eq!(
            crop(&rig),
            Some(Crop {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            })
        );
        assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);
        rig.app.undo_canvas();
        assert_eq!(crop(&rig), None, "one step restores the whole image");
    }

    #[test]
    fn a_crop_is_clamped_and_a_locked_item_ignores_it() {
        use tarragon_canvas::Crop;

        let mut rig = rig_with_items(1);
        rig.app.apply_crop(
            0,
            Crop {
                x: 0.9,
                y: 0.9,
                width: 0.5,
                height: 0.5,
            },
        );
        let stored = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas()
            .items[0]
            .transform
            .crop
            .expect("a crop");
        assert!(stored.x <= 0.5, "x {}", stored.x);
        assert!(stored.y <= 0.5, "y {}", stored.y);

        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| canvas.items[0].locked = true);
        rig.app.apply_crop(
            0,
            Crop {
                x: 0.0,
                y: 0.0,
                width: 0.4,
                height: 0.4,
            },
        );
        let kept = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas()
            .items[0]
            .transform
            .crop
            .expect("a crop");
        assert_eq!(kept, stored, "a locked item keeps its crop");
    }

    #[test]
    fn a_crop_that_finds_the_stored_window_adds_no_step() {
        use tarragon_canvas::Crop;

        let mut rig = rig_with_items(1);
        let crop = Crop {
            x: 0.25,
            y: 0.25,
            width: 0.5,
            height: 0.5,
        };
        rig.app.apply_crop(0, crop);
        rig.app.apply_crop(0, crop);
        rig.app.undo_canvas();
        let stored = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas()
            .items[0]
            .transform
            .crop;
        assert_eq!(stored, None, "the repeat crop added no step");
    }

    #[test]
    fn a_text_edit_adds_one_item_and_one_step() {
        use tarragon_canvas::TextSize;
        use tarragon_ui::canvas::TextKind;

        let mut rig = rig_with_items(1);
        rig.app.apply_text(
            None,
            [10.0, 20.0],
            [80.0, 30.0],
            TextKind::Text(TextSize::M),
            [0xe0, 0x65, 0x40, 0xff],
            "Hello".to_owned(),
        );
        let open = rig.app.canvas.as_ref().expect("the canvas opens");
        let items = &open.document.canvas().items;
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].transform.pos, [10.0, 20.0]);
        assert_eq!(items[1].transform.size, [80.0, 30.0]);
        assert!(matches!(
            &items[1].kind,
            tarragon_canvas::ItemKind::Text { text, size, .. }
                if text == "Hello" && *size == TextSize::M
        ));
        assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);
        rig.app.undo_canvas();
        assert_eq!(
            rig.app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items
                .len(),
            1,
            "one step removes the new item"
        );
    }

    #[test]
    fn a_text_edit_updates_the_item_in_one_step() {
        use tarragon_ui::canvas::TextKind;

        let mut rig = rig_with_items(1);
        rig.app.apply_text(
            None,
            [0.0, 0.0],
            [80.0, 30.0],
            TextKind::Text(tarragon_canvas::TextSize::M),
            [0xe0, 0x65, 0x40, 0xff],
            "Old".to_owned(),
        );
        // The new item is the second one; the edit changes it in place.
        rig.app.apply_text(
            Some(1),
            [0.0, 0.0],
            [220.0, 150.0],
            TextKind::Sticky,
            [0xfa, 0xc7, 0x75, 0xff],
            "Note".to_owned(),
        );
        let kind = |rig: &Rig| {
            rig.app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items[1]
                .kind
                .clone()
        };
        assert!(matches!(
            kind(&rig),
            tarragon_canvas::ItemKind::Sticky { text, .. } if text == "Note"
        ));
        rig.app.undo_canvas();
        assert!(matches!(
            kind(&rig),
            tarragon_canvas::ItemKind::Text { text, .. } if text == "Old"
        ));
    }

    #[test]
    fn a_stale_index_never_turns_an_image_into_text() {
        use tarragon_ui::canvas::TextKind;

        let mut rig = rig_with_items(1);
        rig.app.apply_text(
            Some(0),
            [0.0, 0.0],
            [80.0, 30.0],
            TextKind::Sticky,
            [0, 0, 0, 255],
            "Not here".to_owned(),
        );
        let kind = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas()
            .items[0]
            .kind
            .clone();
        assert!(
            matches!(kind, tarragon_canvas::ItemKind::Image { .. }),
            "the image keeps its kind"
        );

        // An empty edit removes a text item; it never removes another kind.
        rig.app.apply_text(
            Some(0),
            [0.0, 0.0],
            [1.0, 1.0],
            TextKind::Sticky,
            [0, 0, 0, 255],
            String::new(),
        );
        assert_eq!(
            rig.app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items
                .len(),
            1,
            "an empty edit never removes another kind"
        );
    }

    #[test]
    fn an_empty_text_changes_nothing() {
        use tarragon_ui::canvas::TextKind;

        let mut rig = rig_with_items(1);
        rig.app.apply_text(
            None,
            [0.0, 0.0],
            [10.0, 10.0],
            TextKind::Sticky,
            [0, 0, 0, 255],
            "   ".to_owned(),
        );
        assert_eq!(
            rig.app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items
                .len(),
            1,
            "no item for empty text"
        );
    }

    #[test]
    fn an_empty_edit_removes_the_item_in_one_step() {
        use tarragon_ui::canvas::TextKind;

        let mut rig = rig_with_items(1);
        rig.app.apply_text(
            None,
            [10.0, 20.0],
            [80.0, 30.0],
            TextKind::Text(tarragon_canvas::TextSize::M),
            [0xe0, 0x65, 0x40, 0xff],
            "Gone soon".to_owned(),
        );
        rig.app.apply_text(
            Some(1),
            [10.0, 20.0],
            [1.0, 1.0],
            TextKind::Text(tarragon_canvas::TextSize::M),
            [0xe0, 0x65, 0x40, 0xff],
            "  ".to_owned(),
        );
        let len = |rig: &Rig| {
            rig.app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas()
                .items
                .len()
        };
        assert_eq!(len(&rig), 1, "the emptied item is removed");
        assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);
        rig.app.undo_canvas();
        assert_eq!(len(&rig), 2, "one step restores it");
    }

    #[test]
    fn a_reorder_that_changes_nothing_records_no_step() {
        let mut rig = rig_with_items(3);
        // The last item is already at the front.
        rig.app.canvas_selection = vec![2];
        rig.app.apply_selection_action(SelectionAction::BringFront);
        assert_eq!(positions(&rig), [0.0, 150.0, 300.0]);
        assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Saved);
        // No step was added, so undo removes the seed itself.
        rig.app.undo_canvas();
        assert_eq!(positions(&rig).len(), 0);
    }

    #[test]
    fn flipping_the_selection_is_one_display_only_step() {
        let mut rig = rig_with_items(2);
        rig.app.canvas_selection = vec![0];

        rig.app.apply_selection_action(SelectionAction::FlipH);

        let flipped = |rig: &Rig| -> Vec<bool> {
            let canvas = rig
                .app
                .canvas
                .as_ref()
                .expect("the canvas opens")
                .document
                .canvas();
            canvas
                .items
                .iter()
                .map(|item| item.transform.flip_h)
                .collect()
        };
        assert_eq!(flipped(&rig), [true, false]);
        rig.app.undo_canvas();
        assert_eq!(flipped(&rig), [false, false]);
        rig.app.redo_canvas();
        assert_eq!(flipped(&rig), [true, false]);
    }

    #[test]
    fn locking_toggles_the_whole_selection() {
        let mut rig = rig_with_items(2);
        rig.app.canvas_selection = vec![0, 1];

        rig.app.apply_selection_action(SelectionAction::ToggleLock);
        assert_eq!(locked(&rig), [true, true]);

        rig.app.apply_selection_action(SelectionAction::ToggleLock);
        assert_eq!(locked(&rig), [false, false]);

        // Each toggle is its own undo step.
        rig.app.undo_canvas();
        assert_eq!(locked(&rig), [true, true]);
    }
}
