//! The selection and transform tests of the Canvases view.

use egui::{Event, Key, Modifiers};

use super::{
    CanvasEvent, ItemTransform, drag, draw, painted, press, primary, rotated_row, screen_of,
    selectable_row, transform_event,
};

#[test]
fn a_click_on_an_item_selects_it() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    let at = screen_of(&view, [50.0, 40.0]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, false, Modifiers::NONE)],
    );
    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::Select {
            item: 0,
            additive: false
        }),
        "{events:?}"
    );
}

#[test]
fn a_shift_click_adds_to_the_selection() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    let at = screen_of(&view, [50.0, 40.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::PointerMoved(at),
            primary(at, true, Modifiers::SHIFT),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(at),
            primary(at, false, Modifiers::SHIFT),
        ],
    );
    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::Select {
            item: 0,
            additive: true
        }),
        "{events:?}"
    );
}

#[test]
fn a_click_on_the_empty_board_clears_the_selection() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    let at = screen_of(&view, [600.0, 400.0]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, false, Modifiers::NONE)],
    );
    let events = view.take_events();
    assert!(events.contains(&CanvasEvent::ClearSelection), "{events:?}");
}

#[test]
fn a_drag_on_the_empty_board_selects_the_items_it_covers() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![
        selectable_row(0, [0.0, 0.0], [100.0, 80.0]),
        selectable_row(1, [400.0, 0.0], [100.0, 80.0]),
    ]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [-50.0, -50.0]);
    let to = screen_of(&view, [150.0, 150.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );
    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::SelectRect(vec![0])),
        "{events:?}"
    );
}

#[test]
fn a_single_selection_paints_the_info_chip() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![rotated_row(
        0,
        "art.png",
        [0.0, 0.0],
        [100.0, 80.0],
        0.0,
    )]);
    view.set_selection(&[0]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    let chip = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == "art.png  100 × 80")
        .unwrap_or_else(|| panic!("the chip paints"));
    let bottom = screen_of(&view, [0.0, 80.0]);
    assert!(
        chip.1.top() > bottom.y,
        "the chip sits below the frame, above the toolbar"
    );
}

#[test]
fn a_space_held_drag_selects_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [-50.0, -50.0]);
    let to = screen_of(&view, [300.0, 200.0]);
    // Hold Space, then drag the primary button: the board pans, no selection.
    draw(
        &ctx,
        &mut view,
        vec![
            press(Key::Space, Modifiers::NONE),
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );
    let events = view.take_events();
    assert!(
        events.iter().all(|event| !matches!(
            event,
            CanvasEvent::Select { .. } | CanvasEvent::ClearSelection | CanvasEvent::SelectRect(_)
        )),
        "a space-drag selects nothing: {events:?}"
    );
}

#[test]
fn a_band_selects_a_rotated_item_only_over_its_turned_box() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    // Turned a quarter turn, the 100 x 20 frame covers x 40..60, y -40..60;
    // its unrotated frame covers x 0..100, y 0..20.
    view.set_images(vec![rotated_row(
        0,
        "art.png",
        [0.0, 0.0],
        [100.0, 20.0],
        std::f32::consts::FRAC_PI_2,
    )]);
    draw(&ctx, &mut view, Vec::new());
    // This band meets the unrotated frame but not the turned box.
    let from = screen_of(&view, [-100.0, -100.0]);
    let to = screen_of(&view, [20.0, 20.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );
    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::SelectRect(Vec::new())),
        "the turned box is not covered: {events:?}"
    );
}

#[test]
fn a_band_ignores_a_rotated_item_outside_its_turned_frame() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    // A 100 x 100 frame turned 45 degrees about (50, 50) is a diamond whose
    // top-left edge is the line x + y = 100 - 100 / sqrt(2) (~29.3). Its
    // axis-aligned box reaches about -20.7, so a corner band inside the box
    // still misses the diamond.
    view.set_images(vec![rotated_row(
        0,
        "art.png",
        [0.0, 0.0],
        [100.0, 100.0],
        std::f32::consts::FRAC_PI_4,
    )]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [-40.0, -40.0]);
    let to = screen_of(&view, [0.0, 0.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );
    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::SelectRect(Vec::new())),
        "the diamond is not covered: {events:?}"
    );
}

#[test]
fn a_band_selects_a_rotated_item_it_covers() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    // The same 45-degree diamond; a band from (0, 0) to (100, 100) runs
    // through it, so a regression that ignored every turned frame would fail.
    view.set_images(vec![rotated_row(
        0,
        "art.png",
        [0.0, 0.0],
        [100.0, 100.0],
        std::f32::consts::FRAC_PI_4,
    )]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [0.0, 0.0]);
    let to = screen_of(&view, [100.0, 100.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );
    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::SelectRect(vec![0])),
        "the band covers the diamond: {events:?}"
    );
}

#[test]
fn dragging_a_selected_item_moves_it() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [50.0, 40.0]);
    let to = screen_of(&view, [90.0, 70.0]);
    drag(&ctx, &mut view, from, to);
    let items = transform_event(&view.take_events()).expect("a transform event");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].item, 0);
    assert!(
        (items[0].pos[0] - 40.0).abs() < 0.01,
        "x {}",
        items[0].pos[0]
    );
    assert!(
        (items[0].pos[1] - 30.0).abs() < 0.01,
        "y {}",
        items[0].pos[1]
    );
    assert_eq!(items[0].size, [100.0, 80.0]);
    assert_eq!(items[0].rotation, 0.0);
}

#[test]
fn the_release_frame_paints_the_selection_at_the_new_place() {
    // The app applies the move after this frame; the chrome must not flash
    // back to the old place meanwhile.
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![rotated_row(
        0,
        "art.png",
        [0.0, 0.0],
        [100.0, 80.0],
        0.0,
    )]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [50.0, 40.0]);
    let to = screen_of(&view, [90.0, 70.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    let release = draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );
    let chip = painted(&release)
        .into_iter()
        .find(|(text, _)| text == "art.png  100 × 80")
        .unwrap_or_else(|| panic!("the chip paints on the release frame"));
    // The chip hangs below the bottom-left corner, now at scene (40, 110).
    let corner = screen_of(&view, [40.0, 110.0]);
    assert!(
        (chip.1.min.x - corner.x).abs() < 12.0,
        "chip x {} corner x {}",
        chip.1.min.x,
        corner.x
    );
    assert!(chip.1.min.y > corner.y, "chip y {}", chip.1.min.y);
}

#[test]
fn a_locked_item_does_not_move() {
    let mut row = selectable_row(0, [0.0, 0.0], [100.0, 80.0]);
    row.locked = true;
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![row]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [50.0, 40.0]);
    let to = screen_of(&view, [90.0, 70.0]);
    drag(&ctx, &mut view, from, to);
    assert!(
        transform_event(&view.take_events()).is_none(),
        "a locked item ignores a move"
    );
}

#[test]
fn dragging_a_corner_resizes_the_item() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [100.0, 80.0]);
    let to = screen_of(&view, [140.0, 100.0]);
    drag(&ctx, &mut view, from, to);
    let items = transform_event(&view.take_events()).expect("a transform event");
    assert_eq!(items[0].pos, [0.0, 0.0], "the opposite corner stays");
    assert!(
        (items[0].size[0] - 140.0).abs() < 1e-3,
        "width {}",
        items[0].size[0]
    );
    assert!(
        (items[0].size[1] - 100.0).abs() < 1e-3,
        "height {}",
        items[0].size[1]
    );
}

#[test]
fn a_shift_corner_drag_keeps_the_aspect() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [100.0, 80.0]);
    let to = screen_of(&view, [140.0, 80.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::PointerMoved(from),
            primary(from, true, Modifiers::SHIFT),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(to),
            primary(to, false, Modifiers::SHIFT),
        ],
    );
    let items = transform_event(&view.take_events()).expect("a transform event");
    let aspect = items[0].size[0] / items[0].size[1];
    assert!((aspect - 100.0 / 80.0).abs() < 1e-2, "aspect {aspect}");
}

#[test]
fn dragging_the_rotate_handle_turns_the_item() {
    // The rotate handle sits this many screen points above the top edge.
    const ROTATE_GAP: f32 = 28.0;
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let handle_y = -ROTATE_GAP / view.zoom.max(f32::EPSILON);
    let from = screen_of(&view, [50.0, handle_y]);
    // Moving to the right of the centre turns the item a quarter turn.
    let to = screen_of(&view, [200.0, 40.0]);
    drag(&ctx, &mut view, from, to);
    let items = transform_event(&view.take_events()).expect("a transform event");
    let quarter = std::f32::consts::FRAC_PI_2;
    assert!(
        (items[0].rotation - quarter).abs() < 0.05,
        "rotation {}",
        items[0].rotation
    );
}

#[test]
fn a_shift_rotation_snaps_to_15_degrees() {
    // The rotate handle sits this many screen points above the top edge.
    const ROTATE_GAP: f32 = 28.0;
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let handle_y = -ROTATE_GAP / view.zoom.max(f32::EPSILON);
    let from = screen_of(&view, [50.0, handle_y]);
    // Move to -40 degrees from the centre: a 50-degree turn, snapped to 45.
    let angle = -40.0_f32.to_radians();
    let point = [50.0 + 150.0 * angle.cos(), 40.0 + 150.0 * angle.sin()];
    let to = screen_of(&view, point);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::PointerMoved(from),
            primary(from, true, Modifiers::SHIFT),
        ],
    );
    draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(to),
            primary(to, false, Modifiers::SHIFT),
        ],
    );
    let items = transform_event(&view.take_events()).expect("a transform event");
    assert!(
        (items[0].rotation - std::f32::consts::FRAC_PI_4).abs() < 0.02,
        "rotation {}",
        items[0].rotation
    );
}

#[test]
fn dragging_moves_the_whole_selection() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![
        selectable_row(0, [0.0, 0.0], [100.0, 80.0]),
        selectable_row(1, [300.0, 0.0], [100.0, 80.0]),
    ]);
    view.set_selection(&[0, 1]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [50.0, 40.0]);
    let to = screen_of(&view, [90.0, 70.0]);
    drag(&ctx, &mut view, from, to);
    let items = transform_event(&view.take_events()).expect("a transform event");
    assert_eq!(items.len(), 2, "both items move");
    assert!(
        (items[0].pos[0] - 40.0).abs() < 0.01,
        "x {}",
        items[0].pos[0]
    );
    assert!(
        (items[1].pos[0] - 340.0).abs() < 0.01,
        "x {}",
        items[1].pos[0]
    );
}

#[test]
fn a_corner_press_without_a_drag_changes_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let corner = screen_of(&view, [100.0, 80.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(corner),
            primary(corner, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(corner),
            primary(corner, false, Modifiers::NONE),
        ],
    );
    assert!(
        transform_event(&view.take_events()).is_none(),
        "a press with no movement adds no transform"
    );
}

#[test]
fn a_sub_epsilon_resize_is_not_a_change() {
    use super::super::gesture::Gesture;
    use tarragon_canvas::Handle;

    let start = ItemTransform {
        item: 0,
        pos: [0.0, 0.0],
        size: [100.0, 80.0],
        rotation: 0.5,
    };
    let gesture = Gesture::resizing(start, Handle::BottomRight, [100.0, 80.0]);
    assert!(
        gesture.changed([100.005, 80.0], false).is_empty(),
        "a move within the epsilon is no change"
    );
}

#[test]
fn a_rotation_across_the_branch_cut_adds_no_turn() {
    use super::super::gesture::Gesture;

    let start = ItemTransform {
        item: 0,
        pos: [0.0, 0.0],
        size: [100.0, 100.0],
        rotation: 0.0,
    };
    // The item centre is (50, 50). The start is just above the negative x-axis
    // (an angle near -pi) and the end is just below it (near +pi).
    let gesture = Gesture::rotating(start, [50.0 - 100.0, 50.0 - 1.0]);
    let changes = gesture.transforms([50.0 - 100.0, 50.0 + 1.0], false);
    let turn = changes[0].rotation.abs();
    assert!(
        turn < 0.1,
        "crossing the branch cut turns only a little, not a full turn: {turn}"
    );
}

#[test]
fn a_locked_item_does_not_resize() {
    let mut row = selectable_row(0, [0.0, 0.0], [100.0, 80.0]);
    row.locked = true;
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![row]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let from = screen_of(&view, [100.0, 80.0]);
    let to = screen_of(&view, [140.0, 100.0]);
    drag(&ctx, &mut view, from, to);
    assert!(
        transform_event(&view.take_events()).is_none(),
        "a locked item ignores a resize"
    );
}
