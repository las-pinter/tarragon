//! The ghost of a strip drag: it follows the pointer, takes the drop place
//! over the board, and fades once let go.

use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

use super::{CanvasEvent, CanvasView, LIST_WIDTH, open_view, strip};
use tarragon_canvas::DROP_CELL_HEIGHT;

/// Draws frames a 60th of a second apart, so the animations advance.
struct Clock {
    ctx: Context,
    time: f64,
}

impl Clock {
    fn new() -> Self {
        Self {
            ctx: crate::test_support::context(),
            time: 0.0,
        }
    }

    fn frame(&mut self, view: &mut CanvasView, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        self.ctx
            .run_ui(input, |ui| view.show(ui))
            .drop_without_applying_deltas();
    }

    /// Hold still for `frames` frames.
    fn wait(&mut self, view: &mut CanvasView, frames: usize) {
        for _ in 0..frames {
            self.frame(view, Vec::new());
        }
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// A view with one strip cell, a drag started on it and moved to `to`, and
/// time for the ghost to settle. Returns the press point and the cell.
fn drag_to(clock: &mut Clock, view: &mut CanvasView, to: Pos2) -> (Pos2, Rect) {
    view.set_strip(strip(&clock.ctx, 1));
    clock.wait(view, 1);
    let cell = view.strip_rect(0);
    let from = cell.center() + vec2(-6.0, 4.0);
    clock.frame(view, vec![Event::PointerMoved(from), button(from, true)]);
    clock.frame(view, vec![Event::PointerMoved(from + vec2(20.0, 0.0))]);
    clock.frame(view, vec![Event::PointerMoved(to)]);
    clock.wait(view, 20);
    (from, cell)
}

#[test]
fn over_the_sidebar_the_ghost_is_the_thumbnail_under_the_pointer() {
    let mut clock = Clock::new();
    let mut view = open_view();
    let to = Pos2::new(LIST_WIDTH / 2.0, 820.0);

    let (from, cell) = drag_to(&mut clock, &mut view, to);

    let ghost = view.ghost_rect().expect("a ghost shows");
    assert!(
        (ghost.size() - cell.size()).length() < 0.5,
        "{ghost:?} vs {cell:?}"
    );
    // The pointer holds the ghost where it held the cell.
    let held = (from - cell.min) - (to - ghost.min);
    assert!(held.length() < 0.5, "the grab moved by {held:?}");
}

#[test]
fn over_the_board_the_ghost_takes_the_drop_place() {
    let mut clock = Clock::new();
    let mut view = open_view();
    let to = Pos2::new(800.0, 300.0);

    drag_to(&mut clock, &mut view, to);

    let ghost = view.ghost_rect().expect("a ghost shows");
    // A square image drops with its top left at the pointer, one drop cell
    // high and as wide, at the board zoom.
    let side = DROP_CELL_HEIGHT * view.zoom();
    assert!((ghost.min - to).length() < 0.5, "{ghost:?}");
    assert!(
        (ghost.width() - side).abs() < 0.5,
        "{ghost:?} against {side}"
    );
    assert!(
        (ghost.height() - side).abs() < 0.5,
        "{ghost:?} against {side}"
    );
}

#[test]
fn let_go_beside_the_board_the_ghost_fades_and_nothing_drops() {
    let mut clock = Clock::new();
    let mut view = open_view();
    let to = Pos2::new(LIST_WIDTH / 2.0, 820.0);
    drag_to(&mut clock, &mut view, to);

    clock.frame(&mut view, vec![button(to, false)]);

    assert_eq!(view.take_events(), Vec::new());
    assert!(view.ghost_rect().is_some(), "the ghost fades, not vanishes");
    clock.wait(&mut view, 30);
    assert_eq!(view.ghost_rect(), None, "the ghost is gone");
}

#[test]
fn let_go_over_the_board_the_image_drops_where_the_ghost_was() {
    let mut clock = Clock::new();
    let mut view = open_view();
    let to = Pos2::new(800.0, 300.0);
    drag_to(&mut clock, &mut view, to);
    let ghost = view.ghost_rect().expect("a ghost shows");

    clock.frame(&mut view, vec![button(to, false)]);

    let events = view.take_events();
    let [CanvasEvent::DropImages { at, .. }] = events.as_slice() else {
        panic!("expected one drop, got {events:?}");
    };
    let expected = view.point_to_scene(ghost.min).expect("on the board");
    assert!(
        (at[0] - expected[0]).abs() < 0.5 && (at[1] - expected[1]).abs() < 0.5,
        "{at:?} against {expected:?}"
    );
}
