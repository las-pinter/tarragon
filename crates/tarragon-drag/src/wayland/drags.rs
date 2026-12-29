//! Keeps track of the left button and the drags that have not ended.
//!
//! A drop is not the end of a drag: the receiver may still read the files
//! while the user starts the next drag. Such a drag has to keep its source.
//! The types of the source and the picture are open, so that the rules can be
//! tested without a compositor.

use std::sync::Arc;

use wayland_client::protocol::wl_data_device_manager::DndAction;

use crate::{DragId, DropAction};

/// One drag that has not ended.
pub(super) struct Drag<S, P> {
    pub(super) id: DragId,
    pub(super) source: S,
    pub(super) list: Arc<str>,
    pub(super) action: DropAction,
    pub(super) picture: Option<P>,
    dropped: bool,
}

impl<S, P> Drag<S, P> {
    pub(super) fn new(id: DragId, source: S, list: String, picture: Option<P>) -> Self {
        Self {
            id,
            source,
            list: list.into(),
            action: DropAction::Unknown,
            picture,
            dropped: false,
        }
    }
}

/// The left button and the drags that have not ended. At most one of them is
/// not dropped yet.
pub(super) struct Drags<S, P> {
    /// The serial of the left press that is still down and started no drag.
    pressed: Option<u32>,
    list: Vec<Drag<S, P>>,
}

impl<S: PartialEq, P> Drags<S, P> {
    pub(super) fn new() -> Self {
        Self {
            pressed: None,
            list: Vec::new(),
        }
    }

    pub(super) fn press(&mut self, serial: u32) {
        self.pressed = Some(serial);
    }

    /// Forgets the press, because the pointer has left the window.
    pub(super) fn leave(&mut self) {
        self.pressed = None;
    }

    /// The button went up over the window. Returns the drag that this refuses.
    ///
    /// A running drag takes the pointer away from the window. A release that
    /// still arrives here came before the drag, so the compositor has ignored
    /// the request without a word.
    pub(super) fn release(&mut self) -> Option<Drag<S, P>> {
        self.pressed = None;
        self.take_undropped()
    }

    /// The serial to start a drag with. One press starts one drag.
    pub(super) fn take_press(&mut self) -> Option<u32> {
        self.pressed.take()
    }

    /// Adds a drag that has started. Returns the older drag that it replaces:
    /// a new press means that a drag without a drop is over.
    pub(super) fn begin(&mut self, drag: Drag<S, P>) -> Option<Drag<S, P>> {
        let stale = self.take_undropped();
        self.list.push(drag);
        stale
    }

    pub(super) fn find(&mut self, source: &S) -> Option<&mut Drag<S, P>> {
        self.list.iter_mut().find(|drag| drag.source == *source)
    }

    /// Marks the drag as dropped and hands out its picture, which is no longer
    /// needed.
    pub(super) fn dropped(&mut self, source: &S) -> Option<(DragId, Option<P>)> {
        let drag = self.find(source)?;
        drag.dropped = true;
        Some((drag.id, drag.picture.take()))
    }

    /// Removes the drag that is not dropped yet. Drops in progress stay.
    fn take_undropped(&mut self) -> Option<Drag<S, P>> {
        let index = self.list.iter().position(|drag| !drag.dropped)?;
        Some(self.list.remove(index))
    }

    /// Removes the drag of `source`.
    pub(super) fn take(&mut self, source: &S) -> Option<Drag<S, P>> {
        let index = self.list.iter().position(|drag| drag.source == *source)?;
        Some(self.list.remove(index))
    }

    /// Removes every drag.
    pub(super) fn take_all(&mut self) -> Vec<Drag<S, P>> {
        std::mem::take(&mut self.list)
    }
}

/// The action that the compositor reports for a drop.
pub(super) fn drop_action(action: DndAction) -> DropAction {
    if action.contains(DndAction::Move) {
        DropAction::Move
    } else if action.contains(DndAction::Copy) {
        DropAction::Copy
    } else {
        DropAction::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestDrag = Drag<u32, &'static str>;

    fn drag(source: u32) -> TestDrag {
        let id = DragId(u64::from(source));
        Drag::new(id, source, "list".into(), Some("picture"))
    }

    /// Drag 1 has started and is not dropped.
    fn one_running() -> Drags<u32, &'static str> {
        let mut drags = Drags::new();
        drags.begin(drag(1));
        drags
    }

    fn id(drag: Option<TestDrag>) -> Option<DragId> {
        drag.map(|drag| drag.id)
    }

    #[test]
    fn a_drop_in_progress_survives_the_next_drag() {
        let mut drags = one_running();
        drags.dropped(&1);
        assert_eq!(id(drags.begin(drag(2))), None);
        assert_eq!(id(drags.take(&1)), Some(DragId(1)));
    }

    #[test]
    fn a_drag_without_a_drop_gives_way_to_the_next_drag() {
        let mut drags = one_running();
        assert_eq!(id(drags.begin(drag(2))), Some(DragId(1)));
        assert_eq!(id(drags.take(&1)), None);
        assert_eq!(id(drags.take(&2)), Some(DragId(2)));
    }

    #[test]
    fn a_drop_gives_the_picture_back_once() {
        let mut drags = one_running();
        assert_eq!(drags.dropped(&1), Some((DragId(1), Some("picture"))));
        assert_eq!(drags.dropped(&1), Some((DragId(1), None)));
    }

    #[test]
    fn an_end_removes_only_its_own_drag() {
        let mut drags = one_running();
        drags.dropped(&1);
        drags.begin(drag(2));
        assert_eq!(id(drags.take(&2)), Some(DragId(2)));
        assert_eq!(id(drags.take(&2)), None);
        assert_eq!(drags.take_all().len(), 1);
    }

    #[test]
    fn a_release_over_the_window_refuses_the_drag_that_just_started() {
        let mut drags = one_running();
        assert_eq!(id(drags.release()), Some(DragId(1)));
        assert_eq!(id(drags.take(&1)), None);
    }

    #[test]
    fn a_release_over_the_window_keeps_a_drop_in_progress() {
        let mut drags = one_running();
        drags.dropped(&1);
        assert_eq!(id(drags.release()), None);
        assert_eq!(id(drags.take(&1)), Some(DragId(1)));
    }

    #[test]
    fn a_press_starts_only_one_drag() {
        let mut drags: Drags<u32, ()> = Drags::new();
        drags.press(7);
        assert_eq!(drags.take_press(), Some(7));
        assert_eq!(drags.take_press(), None);
    }

    #[test]
    fn a_press_that_has_ended_starts_no_drag() {
        let mut drags: Drags<u32, ()> = Drags::new();
        drags.press(7);
        drags.release();
        assert_eq!(drags.take_press(), None);
        drags.press(8);
        drags.leave();
        assert_eq!(drags.take_press(), None);
    }

    #[test]
    fn the_reported_action_becomes_the_drop_action() {
        assert_eq!(drop_action(DndAction::Copy), DropAction::Copy);
        assert_eq!(drop_action(DndAction::Move), DropAction::Move);
        assert_eq!(drop_action(DndAction::Ask), DropAction::Unknown);
        assert_eq!(drop_action(DndAction::None), DropAction::Unknown);
    }
}
