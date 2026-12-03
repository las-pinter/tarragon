//! The board with no canvas open: the card, its button, and a strip drop.

use std::path::PathBuf;

use egui::{Event, Modifiers, PointerButton, Pos2, vec2};

use super::{CanvasEvent, CanvasView, LIST_WIDTH, draw, painted, row, strip, text_rect};
use crate::canvas::empty::NEW_TEXT;

/// The painted texts of one frame of `view`.
fn texts(ctx: &egui::Context, view: &mut CanvasView) -> Vec<String> {
    let shapes = draw(ctx, view, Vec::new());
    painted(&shapes).into_iter().map(|(text, _)| text).collect()
}

#[test]
fn with_no_canvas_the_board_shows_the_card_and_no_tools() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Harbor")]);
    draw(&ctx, &mut view, Vec::new());

    let seen = texts(&ctx, &mut view);

    assert!(
        seen.iter().any(|text| text == "No canvas selected"),
        "{seen:?}"
    );
    assert!(seen.iter().any(|text| text == NEW_TEXT), "{seen:?}");
    for tool in ["Select", "Eraser", "Fit"] {
        assert!(
            !seen.iter().any(|text| text == tool),
            "{tool} shows: {seen:?}"
        );
    }
}

#[test]
fn with_no_canvases_at_all_the_card_says_so() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    draw(&ctx, &mut view, Vec::new());

    let seen = texts(&ctx, &mut view);

    // The list says "No canvases yet" too, so the card makes it twice.
    let said = seen
        .iter()
        .filter(|text| *text == "No canvases yet")
        .count();
    assert_eq!(said, 2, "{seen:?}");
}

#[test]
fn the_card_button_asks_for_a_new_canvas() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Harbor")]);
    let at = text_rect(&ctx, &mut view, NEW_TEXT).center();

    draw(&ctx, &mut view, crate::test_support::click(at));

    assert_eq!(view.take_events(), vec![CanvasEvent::New]);
}

#[test]
fn a_strip_drag_released_over_the_empty_board_still_reports_the_drop() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_strip(strip(&ctx, 1));
    draw(&ctx, &mut view, Vec::new());
    let from = view.strip_rect(0).center();
    let to = Pos2::new(LIST_WIDTH.midpoint(1400.0), 450.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };

    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(from), button(from, true)],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(from + vec2(20.0, 20.0))],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), button(to, false)],
    );

    let events = view.take_events();
    let [CanvasEvent::DropImages { paths, .. }] = events.as_slice() else {
        panic!("expected one drop, got {events:?}");
    };
    assert_eq!(paths, &[PathBuf::from("/refs/0.png")]);
}

#[test]
fn a_drop_point_on_the_empty_board_stays_under_the_pointer_once_it_opens() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    draw(&ctx, &mut view, Vec::new());
    let pointer = Pos2::new(900.0, 400.0);
    let dropped = view
        .point_to_scene(pointer)
        .expect("the board holds the point");

    // The app opens the new canvas; the board keeps its view.
    view.set_save_state(crate::canvas::SaveState::Saved);
    draw(&ctx, &mut view, Vec::new());

    let shown = view
        .point_to_scene(pointer)
        .expect("the board holds the point");
    assert!(
        (dropped[0] - shown[0]).abs() < 0.5 && (dropped[1] - shown[1]).abs() < 0.5,
        "dropped at {dropped:?}, shown at {shown:?}"
    );
}
