//! Tests for the shared popup row.

use super::{paint_focus_ring, row_frame};
use crate::test_support::{context, input};
use crate::tokens;
use egui::epaint::ClippedShape;
use egui::{Context, CornerRadius, Event, Id, Key, Modifiers, Rect, Shape, Stroke};

/// One frame of a 160 pt row, drawn with `events`; returns its id, rect, and
/// the painted shapes.
struct Drawn {
    id: Id,
    rect: Rect,
    shapes: Vec<ClippedShape>,
}

fn frame(ctx: &Context, events: Vec<Event>) -> Drawn {
    let mut seen = None;
    let output = ctx.run_ui(input(200.0, events), |ui| {
        let (rect, response, _) = row_frame(ui, 160.0);
        seen = Some((response.id, rect));
    });
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    let (id, rect) = seen.expect("the row ran");
    Drawn { id, rect, shapes }
}

fn ring() -> Stroke {
    Stroke::new(tokens::FOCUS_RING_WIDTH, tokens::CORAL_STRONG)
}

fn ring_count(shapes: &[ClippedShape]) -> usize {
    let ring = ring();
    shapes
        .iter()
        .filter(|clipped| matches!(&clipped.shape, Shape::Rect(rect) if rect.stroke == ring))
        .count()
}

fn filled_coral_dark(shapes: &[ClippedShape]) -> bool {
    shapes.iter().any(|clipped| {
        matches!(&clipped.shape, Shape::Rect(rect)
            if rect.fill == tokens::CORAL_DARK && rect.stroke == Stroke::NONE)
    })
}

#[test]
fn a_row_with_the_keyboard_focus_paints_the_coral_ring() {
    let ctx = context();
    let idle = frame(&ctx, Vec::new());
    assert_eq!(ring_count(&idle.shapes), 0, "a ring without focus");
    ctx.memory_mut(|memory| memory.request_focus(idle.id));
    let focused = frame(&ctx, Vec::new());
    assert_eq!(ring_count(&focused.shapes), 1, "no ring on the focused row");
}

#[test]
fn a_hovered_focused_row_keeps_the_fill_and_adds_the_ring() {
    let ctx = context();
    let first = frame(&ctx, Vec::new());
    ctx.memory_mut(|memory| memory.request_focus(first.id));
    let at = first.rect.center();
    let drawn = frame(&ctx, vec![Event::PointerMoved(at)]);
    assert_eq!(ring_count(&drawn.shapes), 1, "no ring on the focused row");
    assert!(
        filled_coral_dark(&drawn.shapes),
        "the hover fill left the focused row"
    );
}

fn tab() -> Event {
    Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn tab_gives_the_first_row_the_keyboard_focus() {
    let ctx = context();
    let idle = frame(&ctx, Vec::new());
    assert_eq!(ring_count(&idle.shapes), 0, "a ring without focus");
    let focused = frame(&ctx, vec![tab()]);
    assert_eq!(ring_count(&focused.shapes), 1, "Tab did not focus the row");
}

/// The menus still drawn with egui buttons use the same ring helper.
#[test]
fn the_ring_helper_marks_a_focused_button() {
    let ctx = context();
    let draw = |ctx: &Context| {
        let mut id = None;
        let output = ctx.run_ui(input(200.0, Vec::new()), |ui| {
            let response = ui.button("Row");
            paint_focus_ring(ui, &response, CornerRadius::same(tokens::RADIUS_L));
            id = Some(response.id);
        });
        let shapes = output.shapes.clone();
        output.drop_without_applying_deltas();
        (id.expect("the button ran"), shapes)
    };
    let (button, idle) = draw(&ctx);
    assert_eq!(ring_count(&idle), 0, "a ring without focus");
    ctx.memory_mut(|memory| memory.request_focus(button));
    let (_, focused) = draw(&ctx);
    assert_eq!(ring_count(&focused), 1, "no ring on the focused button");
}
