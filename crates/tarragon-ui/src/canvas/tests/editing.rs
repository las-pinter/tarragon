//! Editing text items and notes in place: double-click to edit, corner drags
//! that set a label's wrap width or a note's size, and the label size presets
//! of the selection toolbar.

use egui::{Color32, Event, Modifiers, PointerButton, Pos2, Rect, vec2};
use tarragon_canvas::TextSize;

use super::{CanvasEvent, CanvasView, draw, painted, primary, screen_of, text_rect};
use crate::canvas::text::fit::{label_wrap, measured_text};
use crate::canvas::{CanvasTextRow, ItemTransform, TextKind, scene_font};

/// The label text the tests wrap.
const LABEL: &str = "Hello wide world";

/// A row of `kind` at item 1 from (100, 100).
fn row(ctx: &egui::Context, kind: TextKind, text: &str) -> CanvasTextRow {
    let size = match kind {
        TextKind::Text(_) => measured_text(ctx, text, scene_font(kind), f32::INFINITY),
        TextKind::Sticky => vec2(220.0, 150.0),
    };
    CanvasTextRow {
        item: 1,
        rect: Rect::from_min_size(Pos2::new(100.0, 100.0), size),
        text: text.to_owned(),
        kind,
        ink: Color32::WHITE,
        locked: false,
    }
}

/// A view holding `row`, laid out.
fn board_with(ctx: &egui::Context, row: CanvasTextRow) -> CanvasView {
    let mut view = super::open_view();
    view.set_texts(vec![row]);
    draw(ctx, &mut view, Vec::new());
    view
}

/// Two quick clicks at the scene point `at`.
fn double_click(ctx: &egui::Context, view: &mut CanvasView, at: [f32; 2]) {
    let at = screen_of(view, at);
    for _ in 0..2 {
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
}

/// Drag from scene point `from` to `to`, one frame per step.
fn drag_scene(ctx: &egui::Context, view: &mut CanvasView, from: [f32; 2], to: [f32; 2]) {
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
    draw(
        ctx,
        view,
        vec![Event::PointerMoved(to), primary(to, false, Modifiers::NONE)],
    );
}

/// The single transform the last gesture reported.
fn the_transform(view: &mut CanvasView) -> ItemTransform {
    let events = view.take_events();
    let found = events.iter().find_map(|event| match event {
        CanvasEvent::TransformItems(items) => Some(items.clone()),
        _ => None,
    });
    let items = found.unwrap_or_else(|| panic!("no transform in {events:?}"));
    assert_eq!(items.len(), 1, "{items:?}");
    items[0]
}

#[test]
fn a_double_click_on_a_label_opens_its_editor() {
    let ctx = crate::test_support::context();
    let label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let inside = [label.rect.center().x, label.rect.center().y];
    let mut view = board_with(&ctx, label);

    double_click(&ctx, &mut view, inside);

    assert_eq!(view.editing(), Some((Some(1), LABEL)));
}

#[test]
fn a_double_click_on_a_note_opens_its_editor() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, row(&ctx, TextKind::Sticky, "Plan"));

    double_click(&ctx, &mut view, [200.0, 170.0]);

    assert_eq!(view.editing(), Some((Some(1), "Plan")));
}

#[test]
fn a_corner_drag_wraps_a_label_and_keeps_its_font() {
    let ctx = crate::test_support::context();
    let label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let corner = [label.rect.max.x, label.rect.max.y];
    let half = label.rect.width() / 2.0;
    let mut view = board_with(&ctx, label.clone());
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());

    drag_scene(&ctx, &mut view, corner, [corner[0] - half, corner[1]]);

    let moved = the_transform(&mut view);
    let points = scene_font(label.kind);
    let wrapped = measured_text(&ctx, LABEL, points, label_wrap(moved.size[0]));
    assert!((moved.size[0] - half).abs() < 1.0, "{moved:?}");
    assert!((moved.size[1] - wrapped.y).abs() < 0.5, "{moved:?}");
    assert!(
        moved.size[1] > label.rect.height() * 1.5,
        "{moved:?} did not wrap"
    );
    assert_eq!(moved.pos, [100.0, 100.0]);
}

#[test]
fn a_top_corner_drag_keeps_the_label_bottom() {
    let ctx = crate::test_support::context();
    let label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let bottom = label.rect.max.y;
    let corner = [label.rect.max.x, label.rect.min.y];
    let half = label.rect.width() / 2.0;
    let mut view = board_with(&ctx, label);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());

    drag_scene(&ctx, &mut view, corner, [corner[0] - half, corner[1]]);

    let moved = the_transform(&mut view);
    assert!(
        (moved.pos[1] + moved.size[1] - bottom).abs() < 0.5,
        "{moved:?} left the bottom at {bottom}"
    );
}

#[test]
fn a_corner_drag_resizes_a_note_freely() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, row(&ctx, TextKind::Sticky, "Plan"));
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());

    // The note spans (100, 100) to (320, 250).
    drag_scene(&ctx, &mut view, [320.0, 250.0], [400.0, 270.0]);

    let moved = the_transform(&mut view);
    assert!((moved.size[0] - 300.0).abs() < 0.5, "{moved:?}");
    assert!((moved.size[1] - 170.0).abs() < 0.5, "{moved:?}");
}

#[test]
fn a_wrapped_label_paints_on_more_than_one_line() {
    let ctx = crate::test_support::context();
    let mut label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let one_line = label.rect.height();
    label.rect.set_width(label.rect.width() / 2.0);
    let mut view = board_with(&ctx, label);

    let painted_rect = text_rect(&ctx, &mut view, LABEL);

    let zoom = view.zoom();
    assert!(
        painted_rect.height() / zoom > one_line * 1.5,
        "{painted_rect:?} is one line"
    );
}

#[test]
fn an_edit_keeps_a_resized_note_size() {
    let ctx = crate::test_support::context();
    let mut note = row(&ctx, TextKind::Sticky, "Plan");
    note.rect.set_width(300.0);
    note.rect.set_height(90.0);
    let mut view = board_with(&ctx, note);
    double_click(&ctx, &mut view, [200.0, 140.0]);
    view.type_text("Plan B");
    view.take_events();

    view.commit_open_editor(&ctx);

    let events = view.take_events();
    assert!(
        matches!(
            events.as_slice(),
            [CanvasEvent::SetText { size, .. }]
                if (size[0] - 300.0).abs() < 0.01 && (size[1] - 90.0).abs() < 0.01
        ),
        "{events:?}"
    );
}

#[test]
fn an_edit_keeps_a_wrapped_label_width() {
    let ctx = crate::test_support::context();
    let mut label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let width = (label.rect.width() / 2.0).round();
    label.rect.set_width(width);
    let inside = [label.rect.min.x + 10.0, label.rect.min.y + 10.0];
    let mut view = board_with(&ctx, label);
    double_click(&ctx, &mut view, inside);
    view.type_text("Hello wide world again");
    view.take_events();

    view.commit_open_editor(&ctx);

    let events = view.take_events();
    assert!(
        matches!(
            events.as_slice(),
            [CanvasEvent::SetText { size, .. }] if (size[0] - width).abs() < 0.01
        ),
        "{events:?}"
    );
}

#[test]
fn a_size_preset_in_the_toolbar_sets_the_label_size() {
    let ctx = crate::test_support::context();
    let label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let mut view = board_with(&ctx, label);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    let button = text_rect(&ctx, &mut view, "XL").center();

    draw(&ctx, &mut view, crate::test_support::click(button));

    let large = measured_text(
        &ctx,
        LABEL,
        scene_font(TextKind::Text(TextSize::Xl)),
        f32::INFINITY,
    );
    let events = view.take_events();
    let [CanvasEvent::SetTextSize { size, frames }] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(*size, TextSize::Xl);
    assert_eq!(frames.len(), 1);
    assert!((frames[0].size[0] - large.x).abs() < 0.5, "{frames:?}");
    assert!((frames[0].size[1] - large.y).abs() < 0.5, "{frames:?}");
}

#[test]
fn a_selection_with_a_note_has_no_size_presets() {
    let ctx = crate::test_support::context();
    let label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let mut note = row(&ctx, TextKind::Sticky, "Plan");
    note.item = 2;
    note.rect = note.rect.translate(vec2(0.0, 200.0));
    let mut view = super::open_view();
    view.set_texts(vec![label, note]);
    draw(&ctx, &mut view, Vec::new());
    view.set_selection(&[1, 2]);
    draw(&ctx, &mut view, Vec::new());

    let shapes = draw(&ctx, &mut view, Vec::new());

    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(texts.iter().any(|text| text == "Front"), "{texts:?}");
    assert!(!texts.iter().any(|text| text == "XL"), "{texts:?}");
}

#[test]
fn a_right_click_does_not_count_as_a_double_click() {
    let ctx = crate::test_support::context();
    let label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let at = screen_of(
        &board_with(&ctx, label.clone()),
        [label.rect.center().x, label.rect.center().y],
    );
    let mut view = board_with(&ctx, label);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for _ in 0..2 {
        draw(
            &ctx,
            &mut view,
            vec![Event::PointerMoved(at), button(true), button(false)],
        );
    }

    assert_eq!(view.editing(), None);
}

#[test]
fn a_size_preset_scales_a_wrapped_label_width_with_the_font() {
    let ctx = crate::test_support::context();
    let mut label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let width = label.rect.width() / 2.0;
    label.rect.set_width(width);
    let mut view = board_with(&ctx, label);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    let button = text_rect(&ctx, &mut view, "XL").center();

    draw(&ctx, &mut view, crate::test_support::click(button));

    let scale = scene_font(TextKind::Text(TextSize::Xl)) / scene_font(TextKind::Text(TextSize::M));
    let events = view.take_events();
    let [CanvasEvent::SetTextSize { frames, .. }] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert!(
        (frames[0].size[0] - width * scale).abs() < 0.5,
        "{frames:?}, want width {}",
        width * scale
    );
}

#[test]
fn an_open_editor_hides_the_selection_handles() {
    let ctx = crate::test_support::context();
    let mut view = board_with(&ctx, row(&ctx, TextKind::Sticky, "Plan"));
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    double_click(&ctx, &mut view, [200.0, 170.0]);
    let corner = screen_of(&view, [320.0, 250.0]);

    let shapes = draw(&ctx, &mut view, Vec::new());

    let handle_at_corner = shapes.iter().any(|clipped| match &clipped.shape {
        egui::epaint::Shape::Rect(rect) => {
            rect.fill == crate::tokens::TEXT_PRIMARY && rect.rect.contains(corner)
        }
        _ => false,
    });
    assert!(view.editing().is_some(), "the editor did not open");
    assert!(!handle_at_corner, "a handle paints over the editor");
}

#[test]
fn a_locked_label_keeps_its_size_and_shows_no_presets() {
    let ctx = crate::test_support::context();
    let mut label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    label.locked = true;
    let mut view = board_with(&ctx, label);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());

    let shapes = draw(&ctx, &mut view, Vec::new());

    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(texts.iter().any(|text| text == "Lock"), "{texts:?}");
    assert!(!texts.iter().any(|text| text == "XL"), "{texts:?}");
    assert_eq!(view.preset_frames(&ctx, TextSize::Xl), Vec::new());
}

#[test]
fn an_open_editor_hides_the_size_presets() {
    let ctx = crate::test_support::context();
    let label = row(&ctx, TextKind::Text(TextSize::M), LABEL);
    let inside = [label.rect.center().x, label.rect.center().y];
    let mut view = board_with(&ctx, label);
    view.set_selection(&[1]);
    draw(&ctx, &mut view, Vec::new());
    double_click(&ctx, &mut view, inside);

    let shapes = draw(&ctx, &mut view, Vec::new());

    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(view.editing().is_some(), "the editor did not open");
    assert!(!texts.iter().any(|text| text == "XL"), "{texts:?}");
}
