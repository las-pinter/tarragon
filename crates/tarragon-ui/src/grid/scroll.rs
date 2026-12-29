//! What the mouse and a finger may do to the scroll position of the grid.

use egui::scroll_area::{DragScroll, ScrollSource, State};
use egui::style::ScrollAnimation;
use egui::{Id, Ui, Vec2, vec2};

/// What the grid keeps from one frame to the next.
#[derive(Clone, Copy, Default)]
struct LastFrame {
    /// Whether a mouse button was down.
    mouse_down: bool,
    /// Whether the grid rolled on after a flick.
    rolling: bool,
}

/// How the mouse holds the grid during one frame.
///
/// After the first touch egui lets the mouse pan too, but a mouse drag on a
/// tile drags its files. So only a finger pans, and a mouse press stops a grid
/// that rolls after a flick.
#[derive(Clone, Copy)]
pub(super) struct MouseHold {
    id: Id,
    mouse_down: bool,
    held: bool,
    stop: bool,
}

impl MouseHold {
    /// Read the mouse for this frame, before the scroll area is shown.
    pub(super) fn begin(ui: &Ui) -> Self {
        // A press can end in the frame it began in.
        let mouse_down = ui.input(|input| {
            (input.pointer.any_down() || input.pointer.any_pressed()) && !input.any_touches()
        });
        let id = ui.id().with("grid-mouse-hold");
        let last: LastFrame = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        // This covers the frame after the press too, where egui would take the
        // release for a flick.
        let held = mouse_down || last.mouse_down;
        Self {
            id,
            mouse_down,
            held,
            stop: held && last.rolling,
        }
    }

    /// The ways to scroll the grid in this frame.
    pub(super) fn source(self) -> ScrollSource {
        ScrollSource {
            drag: if self.held {
                DragScroll::Never
            } else {
                DragScroll::OnTouch
            },
            ..ScrollSource::default()
        }
    }

    /// Stop a rolling grid. Call this inside the scroll area.
    ///
    /// egui keeps the speed private, but drops it for a scroll that the program
    /// asks for. So this asks for one that is too short to see.
    pub(super) fn stop_roll(self, ui: &Ui) {
        if self.stop {
            ui.scroll_with_delta_animation(vec2(0.0, f32::EPSILON), ScrollAnimation::none());
        }
    }

    /// Remember this frame, after the scroll area was shown.
    pub(super) fn end(self, ui: &Ui, state: &State) {
        let last = LastFrame {
            mouse_down: self.mouse_down,
            rolling: state.velocity() != Vec2::ZERO,
        };
        ui.data_mut(|data| data.insert_temp(self.id, last));
    }
}
