//! The crop mode tests of the Canvases view.

use egui::{Event, Key, Modifiers};

use super::{CanvasEvent, draw, painted, press, primary, selectable_row, text_rect};

/// The dimming colour crop mode paints outside the window.
const DIM: egui::Color32 = egui::Color32::from_black_alpha(120);

/// The item of a `Crop` event, if one fired.
fn crop_event(events: &[CanvasEvent]) -> Option<(usize, tarragon_canvas::Crop)> {
    events.iter().find_map(|event| match event {
        CanvasEvent::Crop { item, crop } => Some((*item, *crop)),
        _ => None,
    })
}

#[test]
fn a_double_click_enters_crop_mode() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    let at = super::screen_of(&view, [50.0, 40.0]);
    for _ in 0..2 {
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
    }
    assert_eq!(view.cropping(), Some(0), "the item is in crop mode");
}

#[test]
fn a_locked_image_does_not_enter_crop_mode() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    let mut row = selectable_row(0, [0.0, 0.0], [100.0, 80.0]);
    row.locked = true;
    view.set_images(vec![row]);
    draw(&ctx, &mut view, Vec::new());
    let at = super::screen_of(&view, [50.0, 40.0]);
    for _ in 0..2 {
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
    }
    assert_eq!(view.cropping(), None, "a locked item has no crop to drag");
}

#[test]
fn leaving_crop_with_a_click_moves_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let at = super::screen_of(&view, [50.0, 40.0]);
    // The press before the double-click may start a move gesture.
    for _ in 0..2 {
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
    }
    assert_eq!(view.cropping(), Some(0));
    view.take_events();
    // A click on the empty board leaves crop mode and starts nothing.
    let outside = super::screen_of(&view, [-200.0, -200.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(outside),
            primary(outside, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(outside),
            primary(outside, false, Modifiers::NONE),
        ],
    );
    assert_eq!(view.cropping(), None);
    let events = view.take_events();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CanvasEvent::TransformItems(_))),
        "the leaving click moves nothing: {events:?}"
    );
}

#[test]
fn an_undo_leaves_crop_mode() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.enter_crop(0);

    draw(&ctx, &mut view, vec![press(Key::Z, Modifiers::COMMAND)]);

    assert_eq!(view.cropping(), None, "an index can renumber under a crop");
}

#[test]
fn a_crop_drag_reports_the_window() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    let from = super::screen_of(&view, [25.0, 20.0]);
    let to = super::screen_of(&view, [75.0, 60.0]);
    super::drag(&ctx, &mut view, from, to);

    let (item, crop) = crop_event(&view.take_events()).expect("a crop event");
    assert_eq!(item, 0);
    assert!((crop.x - 0.25).abs() < 1e-3, "x {}", crop.x);
    assert!((crop.y - 0.25).abs() < 1e-3, "y {}", crop.y);
    assert!((crop.width - 0.5).abs() < 1e-3, "width {}", crop.width);
    assert!((crop.height - 0.5).abs() < 1e-3, "height {}", crop.height);
}

#[test]
fn a_crop_drag_keeps_the_minimum_size() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    // A tiny drag still gives the model's minimum crop.
    let from = super::screen_of(&view, [50.0, 40.0]);
    let to = super::screen_of(&view, [50.5, 40.5]);
    super::drag(&ctx, &mut view, from, to);

    let (_, crop) = crop_event(&view.take_events()).expect("a crop event");
    assert!(crop.width >= 0.05, "width {}", crop.width);
    assert!(crop.height >= 0.05, "height {}", crop.height);
}

#[test]
fn enter_leaves_crop_mode_without_a_crop() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());

    draw(&ctx, &mut view, vec![press(Key::Enter, Modifiers::NONE)]);

    assert_eq!(view.cropping(), None);
    assert_eq!(view.take_events().len(), 0);
}

#[test]
fn enter_keeps_a_window_key_with_crop_mode_on() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.enter_crop(0);
    view.set_keys_blocked(true);

    draw(&ctx, &mut view, vec![press(Key::Enter, Modifiers::NONE)]);

    assert_eq!(
        view.cropping(),
        Some(0),
        "a window over the board keeps Enter"
    );
}

#[test]
fn a_click_outside_leaves_crop_mode() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    let outside = super::screen_of(&view, [-200.0, -200.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(outside),
            primary(outside, true, Modifiers::NONE),
        ],
    );

    assert_eq!(view.cropping(), None);
}

#[test]
fn a_press_on_the_side_panel_leaves_crop_mode() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    draw(&ctx, &mut view, Vec::new());
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    // Outside the board, so outside the image.
    let panel = egui::Pos2::new(8.0, 400.0);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(panel),
            primary(panel, true, Modifiers::NONE),
        ],
    );

    assert_eq!(view.cropping(), None);
}

#[test]
fn the_toolbar_crop_button_enters_crop_mode() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    // The area's first frame only measures it.
    draw(&ctx, &mut view, Vec::new());
    let at = text_rect(&ctx, &mut view, "Crop").center();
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

    assert_eq!(view.cropping(), Some(0));
    assert_eq!(view.take_events().len(), 0, "the view runs crop itself");
}

#[test]
fn the_toolbar_hides_crop_without_a_single_selection() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![
        selectable_row(0, [0.0, 0.0], [100.0, 80.0]),
        selectable_row(1, [200.0, 0.0], [100.0, 80.0]),
    ]);
    view.set_selection(&[0, 1]);
    draw(&ctx, &mut view, Vec::new());
    let labels: Vec<String> = painted(&draw(&ctx, &mut view, Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        !labels.iter().any(|text| text == "Crop"),
        "no single image to crop: {labels:?}"
    );
    assert!(labels.iter().any(|text| text == "Lock"), "{labels:?}");
}

#[test]
fn crop_mode_clears_on_a_canvas_switch() {
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.enter_crop(0);
    view.reset_gesture();
    assert_eq!(view.cropping(), None);
}

#[test]
fn a_crop_paints_the_dimmed_window() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    // A drag in progress paints its window from the press to the pointer.
    let from = super::screen_of(&view, [25.0, 20.0]);
    let to = super::screen_of(&view, [75.0, 60.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    let shapes = draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    let dimmed_at = |at: egui::Pos2| {
        shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::epaint::Shape::Rect(rect)
                    if rect.fill == DIM && rect.rect.contains(at)
            )
        })
    };
    let dims = shapes
        .iter()
        .filter(|clipped| {
            matches!(
                &clipped.shape,
                egui::epaint::Shape::Rect(rect) if rect.fill == DIM
            )
        })
        .count();
    assert!(dims >= 4, "the dimming paints around the window: {dims}");
    assert!(
        dimmed_at(super::screen_of(&view, [2.0, 2.0])),
        "the frame corner is dimmed"
    );
    assert!(
        !dimmed_at(super::screen_of(&view, [50.0, 40.0])),
        "the crop window stays bright"
    );
}

#[test]
fn the_crop_outline_is_at_the_screen_crop() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.enter_crop(0);
    // The area's first frame only measures it; the drag then paints.
    draw(&ctx, &mut view, Vec::new());
    let from = super::screen_of(&view, [25.0, 20.0]);
    let to = super::screen_of(&view, [75.0, 60.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(from),
            primary(from, true, Modifiers::NONE),
        ],
    );
    let shapes = draw(&ctx, &mut view, vec![Event::PointerMoved(to)]);
    let expected = egui::Rect::from_two_pos(from, to);
    let matches_crop = shapes.iter().any(|clipped| match &clipped.shape {
        egui::epaint::Shape::Rect(rect) if rect.stroke.width > 0.0 => {
            (rect.rect.min - expected.min).length() < 0.5
                && (rect.rect.max - expected.max).length() < 0.5
        }
        _ => false,
    });
    assert!(
        matches_crop,
        "a stroked rect at the screen crop {expected:?}"
    );
}

/// A row showing the texture window `uv`, as the app publishes a cropped row.
fn cropped_row(uv: egui::Rect) -> super::CanvasImageRow {
    let mut row = selectable_row(0, [0.0, 0.0], [100.0, 80.0]);
    row.uv = uv;
    row.rotation = 0.0;
    row
}

#[test]
fn a_stored_crop_fills_the_frame_in_crop_mode() {
    // The board paints the stored crop stretched across the frame, so the
    // chrome for it is the frame edge: no dim and no inner window.
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![cropped_row(egui::Rect::from_min_max(
        egui::pos2(0.25, 0.25),
        egui::pos2(0.75, 0.75),
    ))]);
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let dims = shapes
        .iter()
        .filter(|clipped| {
            matches!(
                &clipped.shape,
                egui::epaint::Shape::Rect(rect) if rect.fill == DIM
            )
        })
        .count();
    assert_eq!(dims, 0, "the shown crop fills the frame");
}

#[test]
fn a_second_crop_composes_with_the_shown_window() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![cropped_row(egui::Rect::from_min_max(
        egui::pos2(0.25, 0.25),
        egui::pos2(0.75, 0.75),
    ))]);
    draw(&ctx, &mut view, Vec::new());
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    // The frame shows the crop; its left half maps to texture x 0.25..0.5.
    let from = super::screen_of(&view, [0.0, 0.0]);
    let to = super::screen_of(&view, [50.0, 80.0]);
    super::drag(&ctx, &mut view, from, to);

    let (_, crop) = crop_event(&view.take_events()).expect("a crop event");
    assert!((crop.x - 0.25).abs() < 1e-3, "x {}", crop.x);
    assert!((crop.width - 0.25).abs() < 1e-3, "width {}", crop.width);
    assert!((crop.y - 0.25).abs() < 1e-3, "y {}", crop.y);
    assert!((crop.height - 0.5).abs() < 1e-3, "height {}", crop.height);
}

#[test]
fn a_flipped_crop_maps_through_the_texture_rect() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    // The texture window is reversed by the flip, so the visible left half is
    // the texture's right half.
    view.set_images(vec![cropped_row(egui::Rect::from_min_max(
        egui::pos2(0.75, 0.25),
        egui::pos2(0.25, 0.75),
    ))]);
    draw(&ctx, &mut view, Vec::new());
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    let from = super::screen_of(&view, [0.0, 0.0]);
    let to = super::screen_of(&view, [50.0, 80.0]);
    super::drag(&ctx, &mut view, from, to);

    let (_, crop) = crop_event(&view.take_events()).expect("a crop event");
    assert!((crop.x - 0.5).abs() < 1e-3, "x {}", crop.x);
    assert!((crop.width - 0.25).abs() < 1e-3, "width {}", crop.width);
    assert!((crop.y - 0.25).abs() < 1e-3, "y {}", crop.y);
    assert!((crop.height - 0.5).abs() < 1e-3, "height {}", crop.height);
}

#[test]
fn a_space_drag_in_crop_mode_sets_no_crop() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.enter_crop(0);
    draw(&ctx, &mut view, Vec::new());
    draw(&ctx, &mut view, vec![press(Key::Space, Modifiers::NONE)]);
    let from = super::screen_of(&view, [25.0, 20.0]);
    let to = super::screen_of(&view, [75.0, 60.0]);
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

    assert_eq!(view.take_events().len(), 0, "a pan sets no crop");
    assert_eq!(view.cropping(), Some(0), "the mode stays on");
}

#[test]
fn a_locked_image_over_another_does_not_enter_crop_mode() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    let bottom = selectable_row(0, [0.0, 0.0], [100.0, 80.0]);
    let mut top = selectable_row(1, [0.0, 0.0], [100.0, 80.0]);
    top.locked = true;
    view.set_images(vec![bottom, top]);
    draw(&ctx, &mut view, Vec::new());
    let at = super::screen_of(&view, [50.0, 40.0]);
    for _ in 0..2 {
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
    }

    assert_eq!(view.cropping(), None, "the locked top item takes the click");
}
