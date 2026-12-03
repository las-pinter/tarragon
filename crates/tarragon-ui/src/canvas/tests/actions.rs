//! The selection toolbar and shortcut tests of the Canvases view.

use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

use super::{
    CanvasEvent, CanvasView, SelectionAction, draw, painted, press, primary, selectable_row,
    text_rect,
};

/// Draw one frame with the modifiers set and `key` pressed, and return the
/// events it raised. The key is released afterwards, so the next press of it
/// is not a repeat.
fn key_frame(
    ctx: &Context,
    view: &mut CanvasView,
    key: Key,
    modifiers: Modifiers,
) -> Vec<CanvasEvent> {
    draw(
        ctx,
        view,
        vec![Event::ModifiersChanged(modifiers), press(key, modifiers)],
    );
    let events = view.take_events();
    let release = Event::Key {
        key,
        physical_key: Some(key),
        pressed: false,
        repeat: false,
        modifiers,
    };
    draw(
        ctx,
        view,
        vec![Event::ModifiersChanged(Modifiers::NONE), release],
    );
    events
}

#[test]
fn the_delete_key_removes_the_selection() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    let events = key_frame(&ctx, &mut view, Key::Delete, Modifiers::NONE);
    assert!(
        events.contains(&CanvasEvent::Action(SelectionAction::Delete)),
        "{events:?}"
    );
}

#[test]
fn ctrl_d_duplicates_the_selection() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    let events = key_frame(&ctx, &mut view, Key::D, Modifiers::COMMAND);
    assert!(
        events.contains(&CanvasEvent::Action(SelectionAction::Duplicate)),
        "{events:?}"
    );
}

#[test]
fn the_bracket_keys_send_back_and_bring_front() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    let back = key_frame(&ctx, &mut view, Key::OpenBracket, Modifiers::NONE);
    assert!(
        back.contains(&CanvasEvent::Action(SelectionAction::SendBack)),
        "{back:?}"
    );
    let front = key_frame(&ctx, &mut view, Key::CloseBracket, Modifiers::NONE);
    assert!(
        front.contains(&CanvasEvent::Action(SelectionAction::BringFront)),
        "{front:?}"
    );
}

#[test]
fn ctrl_z_undoes_and_ctrl_shift_z_redoes() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    // Undo works with an empty selection.
    let undo = key_frame(&ctx, &mut view, Key::Z, Modifiers::COMMAND);
    assert!(undo.contains(&CanvasEvent::Undo), "{undo:?}");
    let redo = key_frame(
        &ctx,
        &mut view,
        Key::Z,
        Modifiers::COMMAND | Modifiers::SHIFT,
    );
    assert!(redo.contains(&CanvasEvent::Redo), "{redo:?}");
}

#[test]
fn a_shortcut_takes_its_modifiers_from_the_key_event() {
    // Under X11 the input state can still show no modifiers in the frame that
    // carries the press, so the key event alone must decide.
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, vec![press(Key::D, Modifiers::COMMAND)]);
    let events = view.take_events();
    assert!(
        events.contains(&CanvasEvent::Action(SelectionAction::Duplicate)),
        "{events:?}"
    );
    draw(&ctx, &mut view, vec![press(Key::Z, Modifiers::COMMAND)]);
    let events = view.take_events();
    assert!(events.contains(&CanvasEvent::Undo), "{events:?}");
}

#[test]
fn the_toolbar_shows_its_actions_only_with_a_selection() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    let empty: Vec<String> = painted(&draw(&ctx, &mut view, Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        !empty.iter().any(|text| text == "Front"),
        "no toolbar without a selection: {empty:?}"
    );
    view.set_selection(&[0]);
    // An area's first frame only measures it, so the toolbar paints from the
    // next frame.
    draw(&ctx, &mut view, Vec::new());
    let chosen: Vec<String> = painted(&draw(&ctx, &mut view, Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    for label in ["Front", "Back", "Flip H", "Flip V", "Lock"] {
        assert!(
            chosen.iter().any(|text| text == label),
            "{label} is painted: {chosen:?}"
        );
    }
}

#[test]
fn a_toolbar_button_raises_its_action() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    let at = text_rect(&ctx, &mut view, "Flip H").center();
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
    assert_eq!(
        events,
        vec![CanvasEvent::Action(SelectionAction::FlipH)],
        "the click is the action alone, never a selection change"
    );
}

#[test]
fn a_toolbar_click_commits_the_open_editor() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::T, Modifiers::NONE);
    let at = super::screen_of(&view, [200.0, 200.0]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    assert!(view.editing().is_some(), "the text tool opens an editor");
    view.type_text("Note");
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, false, Modifiers::NONE)],
    );

    let flip = text_rect(&ctx, &mut view, "Flip H").center();
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(flip),
            primary(flip, true, Modifiers::NONE),
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(flip),
            primary(flip, false, Modifiers::NONE),
        ],
    );

    let events = view.take_events();
    assert_eq!(events.len(), 2, "one commit and one action: {events:?}");
    assert!(
        matches!(&events[0], CanvasEvent::SetText { text, .. } if text == "Note"),
        "the editor commits first: {events:?}"
    );
    assert_eq!(events[1], CanvasEvent::Action(SelectionAction::FlipH));
}

/// Draw one frame of the view and a text field in a corner, and return the
/// view's events. The field is drawn after the view so it does not take the
/// board's room.
fn draw_with_field(
    ctx: &Context,
    view: &mut CanvasView,
    text: &mut String,
    id: egui::Id,
    events: Vec<Event>,
) -> Vec<CanvasEvent> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 900.0))),
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| {
        view.show(ui);
        egui::Area::new(egui::Id::new("a-test-field-area"))
            .fixed_pos(Pos2::new(8.0, 8.0))
            .show(ui.ctx(), |ui| {
                ui.add(egui::TextEdit::singleline(text).id(id));
            });
    });
    output.drop_without_applying_deltas();
    view.take_events()
}

#[test]
fn a_focused_text_field_keeps_the_canvas_shortcuts() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    let mut text = String::new();
    let id = egui::Id::new("a-test-field");
    // Draw the field once so its state exists, then give it the keyboard.
    draw_with_field(&ctx, &mut view, &mut text, id, Vec::new());
    ctx.memory_mut(|memory| memory.request_focus(id));
    draw_with_field(&ctx, &mut view, &mut text, id, Vec::new());
    assert!(ctx.text_edit_focused(), "the field holds the keyboard");

    let events = draw_with_field(
        &ctx,
        &mut view,
        &mut text,
        id,
        vec![press(Key::Delete, Modifiers::NONE)],
    );
    assert_eq!(events.len(), 0, "the field keeps Delete: {events:?}");
}

#[test]
fn a_window_over_the_board_keeps_the_canvas_shortcuts() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    view.set_keys_blocked(true);

    let events = key_frame(&ctx, &mut view, Key::Delete, Modifiers::NONE);

    assert_eq!(events.len(), 0, "a window owns the keys: {events:?}");
}

#[test]
fn a_held_shortcut_acts_once() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_images(vec![selectable_row(0, [0.0, 0.0], [100.0, 80.0])]);
    view.set_selection(&[0]);
    draw(&ctx, &mut view, vec![press(Key::D, Modifiers::COMMAND)]);
    let events = view.take_events();
    assert_eq!(events.len(), 1, "the first press acts: {events:?}");

    // A second press without a release is a repeat: it acts on nothing.
    draw(&ctx, &mut view, vec![press(Key::D, Modifiers::COMMAND)]);
    let events = view.take_events();
    assert_eq!(events.len(), 0, "a held key acts once: {events:?}");
}
