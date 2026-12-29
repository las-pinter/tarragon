//! Tests for a press on a tile that becomes a drag of its files.

use egui::{Key, TouchDeviceId, TouchId, TouchPhase, Vec2};

use super::context_menu::{key, right_click, tile_center};
use super::*;
use crate::gallery::drag::DragRequest;
use crate::test_support;

/// A move that is too long for a click.
const FAR: Vec2 = vec2(40.0, 30.0);

/// A gallery drawn twice, so the tiles have rects. On screen under the date
/// sort: a, b, a 2, a 10.
fn drawn(items: Vec<GridItem>) -> (egui::Context, Gallery) {
    let ctx = test_support::context();
    crate::theme::apply_theme(&ctx);
    let mut gallery = Gallery::new(SortMode::Date);
    gallery.set_folder(Some(PathBuf::from("/images")));
    gallery.set_items(items);
    for _ in 0..2 {
        run(&ctx, &mut gallery, Vec::new());
    }
    (ctx, gallery)
}

fn run(ctx: &egui::Context, gallery: &mut Gallery, events: Vec<Event>) {
    frame(ctx, gallery, events).drop_without_applying_deltas();
}

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn primary(pos: Pos2, pressed: bool) -> Event {
    button(pos, PointerButton::Primary, pressed)
}

/// Press the primary button at `from` and move it by `by`, one frame each.
fn press_and_move(ctx: &egui::Context, gallery: &mut Gallery, from: Pos2, by: Vec2) {
    run(ctx, gallery, vec![Event::PointerMoved(from)]);
    run(ctx, gallery, vec![primary(from, true)]);
    run(ctx, gallery, vec![Event::PointerMoved(from + by)]);
}

/// The centre of the tile at display `position`.
fn center(ctx: &egui::Context, gallery: &Gallery, position: usize) -> Pos2 {
    tile_center(ctx, gallery.visible[position])
}

fn path(name: &str) -> PathBuf {
    PathBuf::from("/images").join(name)
}

#[test]
fn a_drag_on_an_unselected_tile_selects_and_takes_only_it() {
    let (ctx, mut gallery) = drawn(items());
    gallery.select_paths(&[path("a.png"), path("b.png")]);
    let from = center(&ctx, &gallery, 2);

    press_and_move(&ctx, &mut gallery, from, FAR);

    assert_eq!(gallery.selected_paths(), [path("a 2.png")]);
    assert_eq!(
        gallery.take_drag_request(),
        Some(DragRequest {
            tile: path("a 2.png"),
            paths: vec![path("a 2.png")],
        })
    );
}

#[test]
fn a_drag_on_a_selected_tile_takes_the_selection_in_display_order() {
    let (ctx, mut gallery) = drawn(items());
    gallery.select_paths(&[path("a 2.png"), path("b.png"), path("a.png")]);
    let revision = gallery.selection_revision();
    let from = center(&ctx, &gallery, 1);

    press_and_move(&ctx, &mut gallery, from, FAR);

    let all = vec![path("a.png"), path("b.png"), path("a 2.png")];
    assert_eq!(
        gallery.take_drag_request(),
        Some(DragRequest {
            tile: path("b.png"),
            paths: all.clone(),
        })
    );
    // The release after the drag is no click, so the selection stays.
    run(&ctx, &mut gallery, vec![primary(from + FAR, false)]);
    assert_eq!(gallery.selected_paths(), all);
    assert_eq!(gallery.selection_revision(), revision);
}

#[test]
fn one_press_gives_one_drag() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 0);
    press_and_move(&ctx, &mut gallery, from, FAR);
    assert!(gallery.take_drag_request().is_some());

    let further = vec![Event::PointerMoved(from + 2.0 * FAR)];
    run(&ctx, &mut gallery, further);

    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn a_press_and_a_long_move_in_one_frame_are_a_drag() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 0);
    run(&ctx, &mut gallery, vec![Event::PointerMoved(from)]);

    let events = vec![primary(from, true), Event::PointerMoved(from + FAR)];
    run(&ctx, &mut gallery, events);

    let request = gallery.take_drag_request().expect("a drag");
    assert_eq!(request.tile, path("a.png"));
}

#[test]
fn a_press_that_hardly_moves_stays_a_click() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 1);

    press_and_move(&ctx, &mut gallery, from, vec2(2.0, 0.0));
    run(&ctx, &mut gallery, vec![primary(from, false)]);

    assert_eq!(gallery.take_drag_request(), None);
    assert_eq!(gallery.selected_paths(), [path("b.png")]);
}

#[test]
fn the_release_ends_the_press_before_another_button_moves() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 1);
    run(&ctx, &mut gallery, vec![Event::PointerMoved(from)]);
    run(&ctx, &mut gallery, vec![primary(from, true)]);
    run(&ctx, &mut gallery, vec![primary(from, false)]);
    let press = button(from, PointerButton::Secondary, true);
    run(&ctx, &mut gallery, vec![press]);

    run(&ctx, &mut gallery, vec![Event::PointerMoved(from + FAR)]);

    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn escape_before_the_move_ends_the_press() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 1);
    run(&ctx, &mut gallery, vec![Event::PointerMoved(from)]);
    run(&ctx, &mut gallery, vec![primary(from, true)]);
    run(&ctx, &mut gallery, vec![key(Key::Escape)]);

    run(&ctx, &mut gallery, vec![Event::PointerMoved(from + FAR)]);

    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn a_drag_with_the_secondary_button_takes_no_files() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 1);
    run(&ctx, &mut gallery, vec![Event::PointerMoved(from)]);
    let press = button(from, PointerButton::Secondary, true);
    run(&ctx, &mut gallery, vec![press]);

    run(&ctx, &mut gallery, vec![Event::PointerMoved(from + FAR)]);

    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn a_drag_between_the_tiles_takes_no_files() {
    let (ctx, mut gallery) = drawn(items());
    let (left, right) = (center(&ctx, &gallery, 0), center(&ctx, &gallery, 1));
    let gap = left + (right - left) / 2.0;

    press_and_move(&ctx, &mut gallery, gap, FAR);

    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn a_drag_on_the_open_menu_does_not_reach_the_tile_below() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 0);
    let index = gallery.visible[0];
    right_click(&ctx, &mut gallery, index);
    run(&ctx, &mut gallery, Vec::new());
    // The menu opens at the pointer, over the tile.
    let on_menu = from + vec2(20.0, 20.0);
    let menu = ctx.layer_id_at(on_menu).expect("a layer");
    assert_eq!(menu.order, egui::Order::Foreground, "the menu is there");

    press_and_move(&ctx, &mut gallery, on_menu, FAR);

    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn a_file_that_left_the_list_during_the_press_is_not_dragged() {
    let (ctx, mut gallery) = drawn(items());
    let from = center(&ctx, &gallery, 0);
    run(&ctx, &mut gallery, vec![Event::PointerMoved(from)]);
    run(&ctx, &mut gallery, vec![primary(from, true)]);
    let mut left = items();
    left.retain(|item| item.path != path("a.png"));
    gallery.set_items(left);

    run(&ctx, &mut gallery, vec![Event::PointerMoved(from + FAR)]);

    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn a_press_that_ended_on_an_empty_grid_does_not_join_the_next_press() {
    let (ctx, mut gallery) = drawn(items());
    let (left, right) = (center(&ctx, &gallery, 0), center(&ctx, &gallery, 1));
    let gap = left + (right - left) / 2.0;
    run(&ctx, &mut gallery, vec![Event::PointerMoved(left)]);
    run(&ctx, &mut gallery, vec![primary(left, true)]);
    gallery.set_items(Vec::new());
    run(&ctx, &mut gallery, vec![primary(left, false)]);
    gallery.set_items(items());

    let events = vec![
        Event::PointerMoved(gap),
        primary(gap, true),
        Event::PointerMoved(gap + FAR),
    ];
    run(&ctx, &mut gallery, events);

    assert_eq!(gallery.take_drag_request(), None);
}

/// Enough images for a grid that scrolls.
fn many() -> Vec<GridItem> {
    (0..400)
        .map(|i| GridItem::new(PathBuf::from(format!("/images/{i:04}.png")), i, None))
        .collect()
}

fn touch(phase: TouchPhase, pos: Pos2) -> Event {
    Event::Touch {
        device_id: TouchDeviceId(1),
        id: TouchId(1),
        phase,
        pos,
        force: None,
    }
}

/// Tap at `pos`. The first touch tells egui about the screen, and only then
/// does a drag pan the grid.
fn tap(ctx: &egui::Context, gallery: &mut Gallery, pos: Pos2) {
    let start = vec![touch(TouchPhase::Start, pos), primary(pos, true)];
    run(ctx, gallery, start);
    let end = vec![touch(TouchPhase::End, pos), primary(pos, false)];
    run(ctx, gallery, end);
    run(ctx, gallery, Vec::new());
}

#[test]
fn a_mouse_drag_after_a_touch_does_not_scroll_the_grid() {
    let (ctx, mut gallery) = drawn(many());
    let from = center(&ctx, &gallery, 0) + vec2(0.0, 300.0);
    tap(&ctx, &mut gallery, from);
    assert!(ctx.input(egui::InputState::has_touch_screen));

    run(&ctx, &mut gallery, vec![primary(from, true)]);
    let mut at = from;
    for _ in 0..5 {
        at.y -= 30.0;
        run(&ctx, &mut gallery, vec![Event::PointerMoved(at)]);
    }
    assert!(gallery.take_drag_request().is_some());
    run(&ctx, &mut gallery, vec![primary(at, false)]);
    for _ in 0..3 {
        run(&ctx, &mut gallery, Vec::new());
    }

    assert!(gallery.scroll_y().abs() < 0.1, "at {}", gallery.scroll_y());
}

/// Pan up by 150 points with a finger and lift it. Returns the scroll offset
/// before the finger went up; the grid rolls on after that.
fn flick(ctx: &egui::Context, gallery: &mut Gallery, from: Pos2) -> f32 {
    let start = vec![touch(TouchPhase::Start, from), primary(from, true)];
    run(ctx, gallery, start);
    let mut at = from;
    for _ in 0..5 {
        at.y -= 30.0;
        let events = vec![touch(TouchPhase::Move, at), Event::PointerMoved(at)];
        run(ctx, gallery, events);
    }
    let panned = gallery.scroll_y();
    let end = vec![touch(TouchPhase::End, at), primary(at, false)];
    run(ctx, gallery, end);
    run(ctx, gallery, Vec::new());
    panned
}

#[test]
fn a_finger_pans_the_grid_and_drags_no_files() {
    let (ctx, mut gallery) = drawn(many());
    let from = center(&ctx, &gallery, 0) + vec2(0.0, 300.0);
    tap(&ctx, &mut gallery, from);

    let panned = flick(&ctx, &mut gallery, from);

    assert!(panned > 50.0, "at {panned}");
    assert!(gallery.scroll_y() > panned + 1.0, "stopped at {panned}");
    assert_eq!(gallery.take_drag_request(), None);
}

#[test]
fn a_mouse_click_stops_a_rolling_grid_for_good() {
    let (ctx, mut gallery) = drawn(many());
    let from = center(&ctx, &gallery, 0) + vec2(0.0, 300.0);
    tap(&ctx, &mut gallery, from);
    let panned = flick(&ctx, &mut gallery, from);
    let rolling = gallery.scroll_y();
    assert!(rolling > panned + 1.0, "the grid does not roll");

    let extent = gallery.scroll_extent();

    let press = vec![Event::PointerMoved(from), primary(from, true)];
    let release = vec![primary(from, false)];
    for events in [press, release, Vec::new(), Vec::new(), Vec::new()] {
        run(&ctx, &mut gallery, events);

        let moved = gallery.scroll_y() - rolling;
        assert!(moved.abs() < 0.1, "moved by {moved}");
        assert_eq!(gallery.scroll_extent(), extent, "the layout jumped");
    }
}

#[test]
fn a_mouse_click_within_one_frame_stops_a_rolling_grid() {
    let (ctx, mut gallery) = drawn(many());
    let from = center(&ctx, &gallery, 0) + vec2(0.0, 300.0);
    tap(&ctx, &mut gallery, from);
    let panned = flick(&ctx, &mut gallery, from);
    let rolling = gallery.scroll_y();
    assert!(rolling > panned + 1.0, "the grid does not roll");

    let click = vec![
        Event::PointerMoved(from),
        primary(from, true),
        primary(from, false),
    ];
    for events in [click, Vec::new(), Vec::new(), Vec::new()] {
        run(&ctx, &mut gallery, events);
    }

    let moved = gallery.scroll_y() - rolling;
    assert!(moved.abs() < 0.1, "rolled on by {moved}");
}

#[test]
fn no_mouse_button_pans_the_grid_after_a_touch() {
    for other in [PointerButton::Secondary, PointerButton::Middle] {
        let (ctx, mut gallery) = drawn(many());
        let from = center(&ctx, &gallery, 0) + vec2(0.0, 300.0);
        tap(&ctx, &mut gallery, from);

        run(&ctx, &mut gallery, vec![button(from, other, true)]);
        let to = from - vec2(0.0, 100.0);
        run(&ctx, &mut gallery, vec![Event::PointerMoved(to)]);
        run(&ctx, &mut gallery, Vec::new());

        let offset = gallery.scroll_y();
        assert!(offset.abs() < 0.1, "{other:?} panned to {offset}");
    }
}
