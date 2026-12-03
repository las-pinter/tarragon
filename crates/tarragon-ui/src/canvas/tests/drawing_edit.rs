//! Editing drawings in place: an arrow or a line follows a drag of either
//! end, and a rectangle or a pen stroke scales by its corner handles.

use egui::epaint::ClippedShape;
use egui::{Color32, Event, Modifiers, Pos2, Rect, Shape, vec2};

use super::{CanvasEvent, CanvasView, draw, primary, screen_of};
use crate::canvas::{CanvasDrawingRow, DrawingKind, ItemTransform};

/// A line at item 0 from (100, 100) to (200, 150).
fn line(locked: bool) -> CanvasDrawingRow {
    CanvasDrawingRow {
        item: 0,
        kind: DrawingKind::Line {
            ink: Color32::WHITE,
            width: 2.0,
            from: [100.0, 100.0],
            to: [200.0, 150.0],
        },
        locked,
    }
}

/// A rectangle at item 0 from (100, 100), 100 by 50.
fn rectangle() -> CanvasDrawingRow {
    CanvasDrawingRow {
        item: 0,
        kind: DrawingKind::Rect {
            ink: Color32::WHITE,
            width: 2.0,
            rect: Rect::from_min_size(Pos2::new(100.0, 100.0), vec2(100.0, 50.0)),
        },
        locked: false,
    }
}

/// A pen stroke at item 0 through (100, 100), (150, 150), and (200, 120).
fn stroke() -> CanvasDrawingRow {
    CanvasDrawingRow {
        item: 0,
        kind: DrawingKind::Stroke {
            ink: Color32::WHITE,
            width: 2.0,
            points: vec![[100.0, 100.0], [150.0, 150.0], [200.0, 120.0]],
        },
        locked: false,
    }
}

/// A view holding `row`, selected and laid out.
fn board_with(ctx: &egui::Context, row: CanvasDrawingRow) -> CanvasView {
    let mut view = super::open_view();
    view.set_drawings(vec![row]);
    view.set_selection(&[0]);
    draw(ctx, &mut view, Vec::new());
    view
}

/// Press at the scene point `from` and move to `to`, without a release.
fn hold_drag(ctx: &egui::Context, view: &mut CanvasView, from: [f32; 2], to: [f32; 2]) {
    let (from, to) = (screen_of(view, from), screen_of(view, to));
    draw(
        ctx,
        view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(ctx, view, vec![Event::PointerMoved(to)]);
}

/// Release the pointer at the scene point `at`.
fn release(ctx: &egui::Context, view: &mut CanvasView, at: [f32; 2]) -> Vec<ClippedShape> {
    let at = screen_of(view, at);
    draw(
        ctx,
        view,
        vec![Event::PointerMoved(at), primary(at, false, Modifiers::NONE)],
    )
}

/// Whether `shapes` hold a line segment from the scene point `from` to `to`.
/// The board paints in the scene's layer transform, so the shapes hold
/// screen points.
fn has_segment(view: &CanvasView, shapes: &[ClippedShape], from: [f32; 2], to: [f32; 2]) -> bool {
    let near = |point: Pos2, want: [f32; 2]| point.distance(screen_of(view, want)) < 0.5;
    shapes.iter().any(|clipped| match &clipped.shape {
        Shape::LineSegment { points, .. } => near(points[0], from) && near(points[1], to),
        _ => false,
    })
}

/// Whether two scene points agree within the screen round trip's rounding.
fn close(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}

/// The ends of the single end change in `events`.
fn the_ends(events: &[CanvasEvent]) -> ([f32; 2], [f32; 2]) {
    let ends: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            CanvasEvent::SetEnds { item: 0, from, to } => Some((*from, *to)),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1, "{events:?}");
    ends[0]
}

/// Whether `events` hold one transform of item 0 to `pos` and `size`.
fn transformed_to(events: &[CanvasEvent], pos: [f32; 2], size: [f32; 2]) -> bool {
    events.iter().any(|event| match event {
        CanvasEvent::TransformItems(items) => {
            items.len() == 1
                && items[0].item == 0
                && close(items[0].pos, pos)
                && close(items[0].size, size)
        }
        _ => false,
    })
}

#[test]
fn dragging_a_line_head_moves_only_that_end() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, line(false));
    hold_drag(&ctx, &mut view, [200.0, 150.0], [260.0, 190.0]);

    release(&ctx, &mut view, [260.0, 190.0]);

    let (from, to) = the_ends(&view.take_events());
    assert!(close(from, [100.0, 100.0]), "the tail moved to {from:?}");
    assert!(close(to, [260.0, 190.0]), "the head is at {to:?}");
}

#[test]
fn dragging_a_line_tail_moves_only_that_end() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, line(false));
    hold_drag(&ctx, &mut view, [100.0, 100.0], [80.0, 40.0]);

    release(&ctx, &mut view, [80.0, 40.0]);

    let (from, to) = the_ends(&view.take_events());
    assert!(close(from, [80.0, 40.0]), "the tail is at {from:?}");
    assert!(close(to, [200.0, 150.0]), "the head moved to {to:?}");
}

#[test]
fn a_line_paints_at_its_dragged_end_before_the_release() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, line(false));
    hold_drag(&ctx, &mut view, [200.0, 150.0], [260.0, 190.0]);

    let shapes = draw(&ctx, &mut view, Vec::new());

    assert!(
        has_segment(&view, &shapes, [100.0, 100.0], [260.0, 190.0]),
        "the line did not follow the drag"
    );
}

#[test]
fn the_release_frame_paints_the_line_at_its_new_end() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, line(false));
    hold_drag(&ctx, &mut view, [200.0, 150.0], [260.0, 190.0]);
    release(&ctx, &mut view, [260.0, 190.0]);

    // The app applies the event after this frame, so the rows must already
    // hold the new end.
    let shapes = draw(&ctx, &mut view, Vec::new());

    assert!(
        has_segment(&view, &shapes, [100.0, 100.0], [260.0, 190.0]),
        "the line jumped back before the app applied the change"
    );
}

#[test]
fn a_locked_line_keeps_its_ends() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, line(true));
    hold_drag(&ctx, &mut view, [200.0, 150.0], [260.0, 190.0]);

    release(&ctx, &mut view, [260.0, 190.0]);

    let events = view.take_events();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CanvasEvent::SetEnds { .. })),
        "{events:?}"
    );
}

#[test]
fn a_corner_drag_scales_a_rectangle() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, rectangle());
    hold_drag(&ctx, &mut view, [200.0, 150.0], [300.0, 200.0]);

    release(&ctx, &mut view, [300.0, 200.0]);

    let events = view.take_events();
    assert!(
        transformed_to(&events, [100.0, 100.0], [200.0, 100.0]),
        "{events:?}"
    );
}

#[test]
fn a_corner_drag_scales_a_pen_stroke() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, stroke());
    hold_drag(&ctx, &mut view, [200.0, 150.0], [300.0, 200.0]);

    release(&ctx, &mut view, [300.0, 200.0]);

    let events = view.take_events();
    assert!(
        transformed_to(&events, [100.0, 100.0], [200.0, 100.0]),
        "{events:?}"
    );
}

#[test]
fn a_fitted_stroke_scales_its_points_into_the_box() {
    let row = stroke();

    let fitted = row.fitted_to(&ItemTransform {
        item: 0,
        pos: [0.0, 0.0],
        size: [200.0, 100.0],
        rotation: 0.0,
    });

    let DrawingKind::Stroke { points, .. } = fitted.kind else {
        panic!("the stroke changed kind");
    };
    assert_eq!(points, [[0.0, 0.0], [100.0, 100.0], [200.0, 40.0]]);
}

#[test]
fn a_fitted_flat_line_keeps_its_flat_axis() {
    let row = CanvasDrawingRow {
        kind: DrawingKind::Line {
            ink: Color32::WHITE,
            width: 2.0,
            from: [100.0, 100.0],
            to: [200.0, 100.0],
        },
        ..line(false)
    };

    let fitted = row.fitted_to(&ItemTransform {
        item: 0,
        pos: [0.0, 10.0],
        size: [50.0, 8.0],
        rotation: 0.0,
    });

    let DrawingKind::Line { from, to, .. } = fitted.kind else {
        panic!("the line changed kind");
    };
    assert_eq!((from, to), ([0.0, 10.0], [50.0, 10.0]));
}

#[test]
fn a_drawing_handle_on_its_outline_takes_the_press() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, rectangle());
    // The handle paints on the outline, which clears the line by a few
    // points; this press sits on the outer half of that handle.
    let handle = screen_of(&view, [200.0, 150.0]) + vec2(8.0, 8.0);
    let to = handle + vec2(40.0, 20.0);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(handle),
            primary(handle, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);

    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );

    let events = view.take_events();
    let resized = events.iter().any(|event| match event {
        CanvasEvent::TransformItems(items) => items[0].size[0] > 100.0 + 1.0,
        _ => false,
    });
    assert!(resized, "the press did not resize: {events:?}");
}
