//! The canvas list tests: the row menu and its Rename and Delete dialogs.

use std::path::PathBuf;

use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2};

use super::{CanvasEvent, CanvasView, draw, painted, press, row, selectable_row, text_rect};

/// Right-click at `at` and draw the menu that opens.
fn right_click(ctx: &Context, view: &mut CanvasView, at: Pos2) {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(ctx, view, vec![Event::PointerMoved(at)]);
    draw(ctx, view, vec![button(true)]);
    draw(ctx, view, vec![button(false)]);
    draw(ctx, view, Vec::new());
}

/// Click the painted text `label`, then draw one more frame.
fn click_text(ctx: &Context, view: &mut CanvasView, label: &str) {
    let at = text_rect(ctx, view, label).center();
    draw(ctx, view, crate::test_support::click(at));
    draw(ctx, view, Vec::new());
}

/// Open the menu of the row named `name` and choose `entry`.
fn choose(ctx: &Context, view: &mut CanvasView, name: &str, entry: &str) {
    let at = text_rect(ctx, view, name).center();
    right_click(ctx, view, at);
    click_text(ctx, view, entry);
}

fn story() -> PathBuf {
    PathBuf::from("/canvases/Story.tcanvas")
}

#[test]
fn the_row_menu_duplicates_the_canvas() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Board"), row("Story")]);
    choose(&ctx, &mut view, "Story", "Duplicate");
    assert_eq!(view.take_events(), [CanvasEvent::Duplicate(story())]);
}

#[test]
fn delete_asks_first_and_then_sends_the_canvas_to_the_trash() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Story")]);
    choose(&ctx, &mut view, "Story", "Delete...");
    assert!(view.dialog_open(), "the confirm opens");
    assert!(
        view.take_events().is_empty(),
        "nothing goes before the confirm"
    );
    click_text(&ctx, &mut view, "Move to Trash");
    assert_eq!(view.take_events(), [CanvasEvent::Delete(story())]);
    assert!(!view.dialog_open());
}

#[test]
fn cancel_closes_the_delete_confirm_with_no_event() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Story")]);
    choose(&ctx, &mut view, "Story", "Delete...");
    click_text(&ctx, &mut view, "Cancel");
    assert_eq!(view.take_events(), Vec::new());
    assert!(!view.dialog_open());
}

/// Open Rename on `Story`, replace the name with `name`, and press Enter.
fn rename_story_to(ctx: &Context, view: &mut CanvasView, name: &str) {
    choose(ctx, view, "Story", "Rename...");
    // The field takes focus and selects its text over the next frames.
    draw(ctx, view, Vec::new());
    draw(ctx, view, Vec::new());
    draw(ctx, view, vec![Event::Text(name.to_owned())]);
    draw(ctx, view, vec![press(Key::Enter, Modifiers::NONE)]);
    draw(ctx, view, Vec::new());
}

#[test]
fn rename_sends_the_new_name() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Board"), row("Story")]);
    rename_story_to(&ctx, &mut view, "Harbor");
    assert_eq!(
        view.take_events(),
        [CanvasEvent::Rename {
            path: story(),
            name: "Harbor".to_owned()
        }]
    );
}

#[test]
fn rename_refuses_the_name_of_another_canvas() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Board"), row("Story")]);
    rename_story_to(&ctx, &mut view, "Board");
    assert_eq!(view.take_events(), Vec::new());
    assert!(view.dialog_open(), "the dialog stays open on a taken name");
    let shapes = draw(&ctx, &mut view, Vec::new());
    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(
        texts
            .iter()
            .any(|text| text.contains("taken") || text.contains("already")),
        "{texts:?}"
    );
}

#[test]
fn an_open_dialog_keeps_delete_away_from_the_board() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Story")]);
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    choose(&ctx, &mut view, "Story", "Delete...");
    view.take_events();
    draw(&ctx, &mut view, vec![press(Key::Delete, Modifiers::NONE)]);
    assert_eq!(view.take_events(), Vec::new());
}
