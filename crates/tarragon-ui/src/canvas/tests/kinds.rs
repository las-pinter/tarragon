//! Selection for every item kind: text items, notes, and drawings are
//! clicked, boxed, moved, and selected all at once like images.

use egui::{Color32, Event, Key, Modifiers, Pos2, Rect, vec2};

use super::{
    CanvasEvent, CanvasView, drag, draw, painted, press, primary, screen_of, selectable_row,
    text_rect, transform_event,
};
use crate::canvas::link::SELECT_ALL_TEXT;
use crate::canvas::{CanvasDrawingRow, CanvasTextRow, DrawingKind, TextKind};

/// A label at item 1 from (200, 0), 120 by 40, with `text`.
fn label(text: &str, locked: bool) -> CanvasTextRow {
    CanvasTextRow {
        item: 1,
        rect: Rect::from_min_size(Pos2::new(200.0, 0.0), vec2(120.0, 40.0)),
        text: text.to_owned(),
        kind: TextKind::Text(tarragon_canvas::TextSize::M),
        ink: Color32::WHITE,
        locked,
    }
}

/// An arrow at item 2 from (0, 200) to (150, 260).
fn arrow() -> CanvasDrawingRow {
    CanvasDrawingRow {
        item: 2,
        kind: DrawingKind::Arrow {
            ink: Color32::WHITE,
            width: 2.0,
            from: [0.0, 200.0],
            to: [150.0, 260.0],
        },
        locked: false,
    }
}

/// A view with an image (0), a label (1), and an arrow (2), laid out.
fn board(ctx: &egui::Context, locked_label: bool) -> CanvasView {
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_texts(vec![label("Idea", locked_label)]);
    view.set_drawings(vec![arrow()]);
    draw(ctx, &mut view, Vec::new());
    view
}

/// Press and release at the scene point `at`.
fn click_at(ctx: &egui::Context, view: &mut CanvasView, at: [f32; 2]) -> Vec<CanvasEvent> {
    let at = screen_of(view, at);
    draw(
        ctx,
        view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    draw(
        ctx,
        view,
        vec![Event::PointerMoved(at), primary(at, false, Modifiers::NONE)],
    );
    view.take_events()
}

#[test]
fn a_click_on_a_text_selects_it() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);

    let events = click_at(&ctx, &mut view, [260.0, 20.0]);

    assert!(
        events.contains(&CanvasEvent::Select {
            item: 1,
            additive: false
        }),
        "{events:?}"
    );
}

#[test]
fn a_click_near_an_arrow_selects_it() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);

    // On the line from (0, 200) to (150, 260), a little off it.
    let events = click_at(&ctx, &mut view, [75.0, 232.0]);

    assert!(
        events.contains(&CanvasEvent::Select {
            item: 2,
            additive: false
        }),
        "{events:?}"
    );
}

#[test]
fn a_selection_rectangle_takes_every_kind_it_meets() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    let from = screen_of(&view, [-20.0, -20.0]);
    let to = screen_of(&view, [400.0, 300.0]);

    drag(&ctx, &mut view, from, to);

    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::SelectRect(vec![0, 1, 2])),
        "{events:?}"
    );
}

#[test]
fn a_selected_text_moves_by_the_drag() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());

    let (from, to) = (
        screen_of(&view, [260.0, 20.0]),
        screen_of(&view, [310.0, 50.0]),
    );
    drag(&ctx, &mut view, from, to);

    let moved = transform_event(&view.take_events()).expect("the drag moves the text");
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].item, 1);
    assert!((moved[0].pos[0] - 250.0).abs() < 0.5, "{moved:?}");
    assert!((moved[0].pos[1] - 30.0).abs() < 0.5, "{moved:?}");
}

#[test]
fn a_selected_arrow_moves_from_the_corner_of_its_points() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    view.set_selection(&[2]);
    draw(&ctx, &mut view, Vec::new());

    let (from, to) = (
        screen_of(&view, [75.0, 230.0]),
        screen_of(&view, [95.0, 240.0]),
    );
    drag(&ctx, &mut view, from, to);

    let moved = transform_event(&view.take_events()).expect("the drag moves the arrow");
    assert_eq!(moved[0].item, 2);
    // The arrow's points span (0, 200) to (150, 260).
    assert!((moved[0].pos[0] - 20.0).abs() < 0.5, "{moved:?}");
    assert!((moved[0].pos[1] - 210.0).abs() < 0.5, "{moved:?}");
    assert!((moved[0].size[0] - 150.0).abs() < 0.5, "{moved:?}");
}

#[test]
fn a_locked_text_stays_put() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, true);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());

    let (from, to) = (
        screen_of(&view, [260.0, 20.0]),
        screen_of(&view, [310.0, 50.0]),
    );
    drag(&ctx, &mut view, from, to);

    assert_eq!(transform_event(&view.take_events()), None);
}

#[test]
fn a_text_paints_at_its_move_preview() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    let before = text_rect(&ctx, &mut view, "Idea");
    let from = screen_of(&view, [260.0, 20.0]);
    let to = screen_of(&view, [310.0, 50.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );

    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);

    // The gesture reads the pointer after the board paints, so the preview
    // shows from the next frame, as it does for an image.
    let shapes = draw(&ctx, &mut view, Vec::new());

    let during = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == "Idea")
        .expect("the label paints")
        .1;
    let moved = during.min - before.min;
    let want = to - from;
    assert!(
        (moved - want).length() < 1.0,
        "moved {moved:?}, want {want:?}"
    );
}

#[test]
fn ctrl_a_selects_every_item() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);

    draw(&ctx, &mut view, vec![press(Key::A, Modifiers::COMMAND)]);

    assert_eq!(view.take_events(), [CanvasEvent::SelectRect(vec![0, 1, 2])]);
}

#[test]
fn select_all_in_the_board_menu_selects_every_item() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    let spot = screen_of(&view, [600.0, 400.0]);
    let button = |pressed| Event::PointerButton {
        pos: spot,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(spot), button(true), button(false)],
    );
    let row = text_rect(&ctx, &mut view, SELECT_ALL_TEXT).center();

    draw(&ctx, &mut view, crate::test_support::click(row));

    assert_eq!(view.take_events(), [CanvasEvent::SelectRect(vec![0, 1, 2])]);
}

#[test]
fn a_text_selection_has_no_flip_or_crop_buttons() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());

    let shapes = draw(&ctx, &mut view, Vec::new());

    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(texts.iter().any(|text| text == "Front"), "{texts:?}");
    for image_only in ["Flip H", "Flip V", "Crop"] {
        assert!(
            !texts.iter().any(|text| text == image_only),
            "{image_only} shows: {texts:?}"
        );
    }
}

#[test]
fn the_release_frame_keeps_the_toolbar_over_a_moved_text() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    let before = text_rect(&ctx, &mut view, "Front");
    let from = screen_of(&view, [260.0, 20.0]);
    let to = screen_of(&view, [310.0, 50.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);

    // The app applies the move after this frame paints, so the rows must
    // already sit at the new place, or the chrome flashes back.
    let shapes = draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );

    let after = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == "Front")
        .expect("the toolbar paints")
        .1;
    let moved = after.center().x - before.center().x;
    let want = to.x - from.x;
    assert!(
        (moved - want).abs() < 1.0,
        "the toolbar moved {moved}, want {want}"
    );
}

#[test]
fn the_release_frame_keeps_the_toolbar_over_a_moved_arrow() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    view.set_selection(&[2]);
    draw(&ctx, &mut view, Vec::new());
    let before = text_rect(&ctx, &mut view, "Front");
    let from = screen_of(&view, [75.0, 230.0]);
    let to = screen_of(&view, [135.0, 230.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);

    let shapes = draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );

    let after = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == "Front")
        .expect("the toolbar paints")
        .1;
    let moved = after.center().x - before.center().x;
    let want = to.x - from.x;
    assert!(
        (moved - want).abs() < 1.0,
        "the toolbar moved {moved}, want {want}"
    );
}

#[test]
fn a_selected_text_shows_a_coral_outline_around_it() {
    let ctx = crate::test_support::context();
    let mut view = board(&ctx, false);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    let box_min = screen_of(&view, [200.0, 0.0]);
    let box_max = screen_of(&view, [320.0, 40.0]);

    let shapes = draw(&ctx, &mut view, Vec::new());

    let label_box = Rect::from_min_max(box_min, box_max);
    let outlined = shapes.iter().any(|clipped| match &clipped.shape {
        egui::epaint::Shape::Path(path) => {
            let bounds = Rect::from_points(&path.points);
            path.closed
                && path.stroke.color == egui::epaint::ColorMode::Solid(crate::tokens::CORAL_BRIGHT)
                && (bounds.min - label_box.min).length() < 1.0
                && (bounds.max - label_box.max).length() < 1.0
        }
        _ => false,
    });
    assert!(outlined, "no outline around the label");
}
