//! The text item and sticky note tests of the Canvases view.

use egui::{Event, Key, Modifiers, Pos2, Rect};

use tarragon_canvas::TextSize;

use crate::canvas::{CanvasTextRow, TextKind, Tool};

use super::{CanvasEvent, CanvasView, draw, painted, press, primary, selectable_row};

/// A text row at a scene rect.
fn text_row(
    item: usize,
    text: &str,
    min: [f32; 2],
    size: [f32; 2],
    kind: TextKind,
) -> CanvasTextRow {
    CanvasTextRow {
        item,
        rect: Rect::from_min_size(Pos2::new(min[0], min[1]), egui::vec2(size[0], size[1])),
        text: text.to_owned(),
        kind,
        ink: egui::Color32::WHITE,
        locked: false,
    }
}

/// Draw a frame with `key` pressed, then release it so the next press is not
/// a repeat.
fn key_frame(ctx: &egui::Context, view: &mut CanvasView, key: Key) -> Vec<CanvasEvent> {
    draw(ctx, view, vec![press(key, Modifiers::NONE)]);
    let events = view.take_events();
    draw(
        ctx,
        view,
        vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    events
}

/// A press and release at a scene point.
fn click(ctx: &egui::Context, view: &mut CanvasView, scene: [f32; 2]) {
    let at = super::screen_of(view, scene);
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
}

/// The centre of the first circle painted in the `fill` colour. A new area
/// fades in, so only the colour channels are compared.
fn circle_center(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32) -> Option<Pos2> {
    fn collect(shape: &egui::epaint::Shape, fill: egui::Color32, out: &mut Option<Pos2>) {
        match shape {
            egui::epaint::Shape::Circle(circle)
                if (circle.fill.r(), circle.fill.g(), circle.fill.b())
                    == (fill.r(), fill.g(), fill.b()) =>
            {
                *out = Some(circle.center);
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, fill, out);
                }
            }
            _ => {}
        }
    }
    let mut out = None;
    for clipped in shapes {
        collect(&clipped.shape, fill, &mut out);
    }
    out
}

#[test]
fn the_tool_keys_switch_the_tool() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    assert_eq!(view.tool(), Tool::Text);
    key_frame(&ctx, &mut view, Key::N);
    assert_eq!(view.tool(), Tool::Sticky);
    key_frame(&ctx, &mut view, Key::V);
    assert_eq!(view.tool(), Tool::Select);
}

#[test]
fn a_space_press_pans_instead_of_placing_text() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    assert_eq!(view.tool(), Tool::Text);
    // Space goes down first; the next frame presses the primary button on the
    // board, which a pan would do.
    draw(&ctx, &mut view, vec![press(Key::Space, Modifiers::NONE)]);
    let at = super::screen_of(&view, [0.0, 0.0]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    assert!(
        view.editing().is_none(),
        "a Space press pans the board and places no text"
    );
}

#[test]
fn an_off_screen_text_row_paints_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    // One frame settles the visible scene around the test board.
    draw(&ctx, &mut view, Vec::new());
    view.set_texts(vec![text_row(
        0,
        "CULLME",
        [100_000.0, 100_000.0],
        [120.0, 40.0],
        TextKind::Text(TextSize::M),
    )]);

    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        !painted(&shapes).iter().any(|(text, _)| text == "CULLME"),
        "a text outside the scene paints nothing"
    );
}

#[test]
fn a_text_row_at_the_visible_edge_still_paints() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    // Half the text sits beyond the edge.
    let center = view.scene.max + egui::vec2(10.0, 10.0);
    view.set_texts(vec![text_row(
        0,
        "EDGE",
        [center.x - 60.0, center.y - 20.0],
        [120.0, 40.0],
        TextKind::Text(TextSize::M),
    )]);

    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        painted(&shapes).iter().any(|(text, _)| text == "EDGE"),
        "a text just inside the edge paints"
    );
}

#[test]
fn a_text_row_paints_its_text() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_texts(vec![text_row(
        0,
        "Forest spirits",
        [0.0, 0.0],
        [120.0, 30.0],
        TextKind::Text(TextSize::M),
    )]);
    let labels: Vec<String> = painted(&draw(&ctx, &mut view, Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        labels.iter().any(|text| text == "Forest spirits"),
        "{labels:?}"
    );
}

#[test]
fn a_sticky_note_paints_a_tinted_box() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    let mut row = text_row(
        0,
        "Keep the palette cold",
        [0.0, 0.0],
        [220.0, 150.0],
        TextKind::Sticky,
    );
    row.ink = egui::Color32::from_rgb(0xfa, 0xc7, 0x75);
    view.set_texts(vec![row]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    let tint = egui::Color32::from_rgba_unmultiplied(0xfa, 0xc7, 0x75, 40);
    let tinted = shapes.iter().any(|clipped| {
        matches!(
            &clipped.shape,
            egui::epaint::Shape::Rect(rect) if rect.fill == tint
        )
    });
    assert!(tinted, "the note paints its tinted background");
    let labels: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(
        labels.iter().any(|text| text == "Keep the palette cold"),
        "{labels:?}"
    );
}

#[test]
fn a_note_wraps_its_text_inside_the_box() {
    fn rows(shape: &egui::epaint::Shape, text: &str) -> Option<usize> {
        match shape {
            egui::epaint::Shape::Text(shape) if shape.galley.text() == text => {
                Some(shape.galley.rows.len())
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().find_map(|s| rows(s, text)),
            _ => None,
        }
    }
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    let long = "Keep the palette cold, and warm accents only on the lanterns";
    view.set_texts(vec![text_row(
        0,
        long,
        [0.0, 0.0],
        [220.0, 150.0],
        TextKind::Sticky,
    )]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    let count = shapes
        .iter()
        .find_map(|clipped| rows(&clipped.shape, long))
        .expect("the note paints its text");
    assert!(count > 1, "a long note wraps inside its box: {count} rows");
}

#[test]
fn the_text_tool_places_and_commits_a_label() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [-200.0, -200.0]);
    assert!(view.editing().is_some(), "the click opens an editor");
    view.type_text("Hello");
    let events = key_frame(&ctx, &mut view, Key::Enter);

    let (item, kind, text) = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText {
                item, kind, text, ..
            } => Some((*item, *kind, text.clone())),
            _ => None,
        })
        .expect("a text commit");
    assert_eq!(item, None, "a new item");
    assert_eq!(kind, TextKind::Text(TextSize::M));
    assert_eq!(text, "Hello");
    assert_eq!(view.editing(), None);
}

#[test]
fn a_click_on_an_existing_text_edits_it() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_texts(vec![text_row(
        3,
        "Old",
        [0.0, 0.0],
        [100.0, 30.0],
        TextKind::Text(TextSize::S),
    )]);
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [20.0, 10.0]);
    assert_eq!(view.editing(), Some((Some(3), "Old")));
    view.type_text("New");
    let events = key_frame(&ctx, &mut view, Key::Enter);
    let (item, text) = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText { item, text, .. } => Some((*item, text.clone())),
            _ => None,
        })
        .expect("a text commit");
    assert_eq!(item, Some(3));
    assert_eq!(text, "New");
}

#[test]
fn escape_cancels_an_edit() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Never");
    let events = key_frame(&ctx, &mut view, Key::Escape);
    assert_eq!(events.len(), 0, "a cancel reports nothing");
    assert_eq!(view.editing(), None);
}

#[test]
fn an_empty_text_commits_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    let events = key_frame(&ctx, &mut view, Key::Enter);
    assert_eq!(events.len(), 0, "an empty label adds no item");
    assert_eq!(view.editing(), None);
}

#[test]
fn an_empty_edit_of_an_existing_item_asks_to_remove_it() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_texts(vec![text_row(
        3,
        "Old",
        [0.0, 0.0],
        [100.0, 30.0],
        TextKind::Text(TextSize::S),
    )]);
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [20.0, 10.0]);
    view.type_text("");
    let events = key_frame(&ctx, &mut view, Key::Enter);
    let (item, text) = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText { item, text, .. } => Some((*item, text.clone())),
            _ => None,
        })
        .expect("a removal commit");
    assert_eq!(item, Some(3));
    assert_eq!(text, "");
    assert_eq!(view.editing(), None);
}

#[test]
fn a_canvas_switch_commits_the_open_editor() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_rows(vec![super::row("Board")]);
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [10.0, 10.0]);
    view.type_text("Keep me");
    let at = super::text_rect(&ctx, &mut view, "Board").center();
    draw(&ctx, &mut view, crate::test_support::click(at));
    let events = view.take_events();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, CanvasEvent::SetText { text, .. } if text == "Keep me")),
        "the switch commits the typed text: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, CanvasEvent::Open(_))),
        "the row click still asks to open: {events:?}"
    );
    assert_eq!(view.editing(), None, "the editor closes");
}

#[test]
fn the_app_can_commit_an_open_editor() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [10.0, 10.0]);
    view.type_text("Typed");
    view.commit_open_editor(&ctx);
    let events = view.take_events();
    let (item, text) = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText { item, text, .. } => Some((*item, text.clone())),
            _ => None,
        })
        .expect("a commit without a board frame");
    assert_eq!(item, None);
    assert_eq!(text, "Typed");
    assert_eq!(view.editing(), None, "the editor closes");
}

#[test]
fn a_window_over_the_board_keeps_the_editor_keys() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [10.0, 10.0]);
    view.type_text("Hidden");
    view.set_keys_blocked(true);
    let events = key_frame(&ctx, &mut view, Key::Enter);
    assert_eq!(events.len(), 0, "the window owns the Enter key");
    assert_eq!(
        view.editing(),
        Some((None, "Hidden")),
        "the editor keeps its text"
    );
}

#[test]
fn the_size_and_ink_choices_reach_the_commit() {
    let ctx = crate::test_support::context();
    // No fade-in, so the swatch colours match exactly.
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    // The choices paint from the second frame.
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let blue = egui::Color32::from_rgb(0x34, 0x98, 0xdb);
    let ink = circle_center(&shapes, blue).expect("the blue swatch paints");
    let xl = super::text_rect(&ctx, &mut view, "XL").center();
    for at in [xl, ink] {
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
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Big");
    let events = key_frame(&ctx, &mut view, Key::Enter);
    let (kind, ink) = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText { kind, ink, .. } => Some((*kind, *ink)),
            _ => None,
        })
        .expect("a text commit");
    assert_eq!(kind, TextKind::Text(TextSize::Xl));
    assert_eq!(ink, [0x34, 0x98, 0xdb, 255]);
}

#[test]
fn a_canvas_switch_closes_the_editor() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Cue");

    view.reset_gesture();

    assert_eq!(view.editing(), None, "a switch drops the open edit");
}

#[test]
fn a_press_on_the_panel_keeps_the_editor() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Keep");
    view.take_events();
    // A press in the canvas list is not a board press, so it neither commits
    // nor places.
    let panel = egui::Pos2::new(80.0, 300.0);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(panel),
            primary(panel, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(panel),
            primary(panel, false, Modifiers::NONE),
        ],
    );

    assert_eq!(view.editing(), Some((None, "Keep")));
    assert_eq!(view.take_events().len(), 0, "a panel press changes nothing");
}

#[test]
fn changing_the_ink_keeps_the_editor_open() {
    let ctx = crate::test_support::context();
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Tint");
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let blue = egui::Color32::from_rgb(0x34, 0x98, 0xdb);
    let ink = circle_center(&shapes, blue).expect("the blue swatch paints");
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(ink),
            primary(ink, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(ink),
            primary(ink, false, Modifiers::NONE),
        ],
    );
    assert!(view.editing().is_some(), "the swatch keeps the editor");
    let events = key_frame(&ctx, &mut view, Key::Enter);
    let ink = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText { ink, .. } => Some(*ink),
            _ => None,
        })
        .expect("a text commit");
    assert_eq!(ink, [0x34, 0x98, 0xdb, 255]);
}

#[test]
fn the_bar_switches_the_tool() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    let text = super::text_rect(&ctx, &mut view, "Text").center();
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(text),
            primary(text, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(text),
            primary(text, false, Modifiers::NONE),
        ],
    );
    assert_eq!(view.tool(), Tool::Text);
}

#[test]
fn a_size_choice_reaches_an_open_editor() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Big");
    let xl = super::text_rect(&ctx, &mut view, "XL").center();
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(xl), primary(xl, true, Modifiers::NONE)],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(xl), primary(xl, false, Modifiers::NONE)],
    );
    assert!(view.editing().is_some(), "the size click keeps the editor");
    let events = key_frame(&ctx, &mut view, Key::Enter);
    let kind = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText { kind, .. } => Some(*kind),
            _ => None,
        })
        .expect("a text commit");
    assert_eq!(kind, TextKind::Text(TextSize::Xl));
}

#[test]
fn a_swatch_click_keeps_the_keyboard() {
    let ctx = crate::test_support::context();
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Tint");
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let blue = egui::Color32::from_rgb(0x34, 0x98, 0xdb);
    let ink = circle_center(&shapes, blue).expect("the blue swatch paints");
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(ink),
            primary(ink, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(ink),
            primary(ink, false, Modifiers::NONE),
        ],
    );
    // Typing still reaches the field after the swatch took a click.
    draw(&ctx, &mut view, vec![Event::Text("!".into())]);
    assert_eq!(view.editing(), Some((None, "Tint!")));
}

#[test]
fn a_document_action_closes_the_editor() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_texts(vec![text_row(
        0,
        "Old",
        [0.0, 0.0],
        [100.0, 30.0],
        TextKind::Text(TextSize::S),
    )]);
    // The toolbar draws around a selection of image rows.
    view.set_images(vec![selectable_row(1, [200.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [20.0, 10.0]);
    assert!(view.editing().is_some());
    let front = super::text_rect(&ctx, &mut view, "Front").center();
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(front),
            primary(front, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(front),
            primary(front, false, Modifiers::NONE),
        ],
    );
    assert_eq!(
        view.editing(),
        None,
        "a reorder index no longer names the text"
    );
}

#[test]
fn text_paints_in_item_order() {
    let ctx = crate::test_support::context();
    // An image under a text: the placeholder paints first, the text after.
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_texts(vec![text_row(
        1,
        "Zed",
        [0.0, 0.0],
        [60.0, 30.0],
        TextKind::Text(TextSize::M),
    )]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        text_after_placeholder(&shapes),
        "the text at index 1 paints last"
    );

    // A text under an image: the text paints first.
    let mut view = super::open_view();
    view.set_texts(vec![text_row(
        0,
        "Zed",
        [0.0, 0.0],
        [60.0, 30.0],
        TextKind::Text(TextSize::M),
    )]);
    view.set_images(vec![selectable_row(1, [0.0, 0.0], [100.0, 80.0])]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        !text_after_placeholder(&shapes),
        "the text at index 0 paints first"
    );
}

/// Whether the "Zed" text paints after the image placeholder in the shape
/// list, in paint order.
fn text_after_placeholder(shapes: &[egui::epaint::ClippedShape]) -> bool {
    fn walk(shape: &egui::epaint::Shape, seen: &mut Vec<bool>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                if text.galley.job.text == "Zed" {
                    seen.push(true);
                }
            }
            // Only the board counts: the sidebar's folder button shares the
            // placeholder fill.
            egui::epaint::Shape::Rect(rect)
                if rect.fill == crate::tokens::BG_TERTIARY
                    && rect.rect.width() > 50.0
                    && rect.rect.left() >= super::LIST_WIDTH =>
            {
                seen.push(false);
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, seen);
                }
            }
            _ => {}
        }
    }
    let mut seen = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, &mut seen);
    }
    match (
        seen.iter().position(|text| *text),
        seen.iter().position(|text| !*text),
    ) {
        (Some(text), Some(placeholder)) => text > placeholder,
        _ => panic!("the text and the placeholder both paint: {seen:?}"),
    }
}

#[test]
fn an_outside_click_commits_and_places_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::T);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("One");
    click(&ctx, &mut view, [300.0, 300.0]);

    let events = view.take_events();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, CanvasEvent::SetText { text, .. } if text == "One")),
        "{events:?}"
    );
    assert_eq!(view.editing(), None, "the closing click places nothing");
}

#[test]
fn the_sticky_tool_places_a_note() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    key_frame(&ctx, &mut view, Key::N);
    click(&ctx, &mut view, [0.0, 0.0]);
    view.type_text("Note");
    // A note takes a newline on Enter, so Ctrl+Enter commits it.
    draw(&ctx, &mut view, vec![press(Key::Enter, Modifiers::COMMAND)]);
    let events = view.take_events();
    let (kind, size) = events
        .iter()
        .find_map(|event| match event {
            CanvasEvent::SetText { kind, size, .. } => Some((*kind, *size)),
            _ => None,
        })
        .expect("a note commit");
    assert_eq!(kind, TextKind::Sticky);
    assert_eq!(size, [220.0, 150.0]);
}

#[test]
fn a_text_tool_keeps_the_selection_still() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    key_frame(&ctx, &mut view, Key::T);
    let events = view.take_events();
    assert_eq!(events.len(), 0);
    // A press with the text tool never selects or clears.
    click(&ctx, &mut view, [50.0, 40.0]);
    let events = view.take_events();
    assert!(
        !events.iter().any(|event| matches!(
            event,
            CanvasEvent::Select { .. } | CanvasEvent::ClearSelection
        )),
        "{events:?}"
    );
}
