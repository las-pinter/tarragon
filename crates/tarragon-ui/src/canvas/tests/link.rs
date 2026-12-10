//! The image link entry points: the board menu, the link dialog, and the
//! paste on the empty board.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, vec2};

use super::{CanvasEvent, CanvasView, draw, image_row, open_view, painted, press, text_rect};
use crate::canvas::link::{ADD_LINK_TEXT, FIELD_ID, NOT_A_LINK, PASTE_TEXT, PLAIN_HTTP};

/// The events of a secondary click at `at`.
fn right_click(at: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(at), button(true), button(false)]
}

/// Whether one frame of `view` paints `want`.
fn shows(ctx: &egui::Context, view: &mut CanvasView, want: &str) -> bool {
    let shapes = draw(ctx, view, Vec::new());
    painted(&shapes).iter().any(|(text, _)| text == want)
}

/// A view with a canvas open and its board laid out, and the screen point
/// of an empty board spot with its scene point.
fn board_spot(ctx: &egui::Context) -> (CanvasView, Pos2, [f32; 2]) {
    let mut view = open_view();
    draw(ctx, &mut view, Vec::new());
    let screen = view.board_area.center() + vec2(200.0, 120.0);
    let at = view
        .point_to_scene(screen)
        .expect("the spot lies on the board");
    (view, screen, at)
}

#[test]
fn a_right_click_on_the_empty_board_offers_paste_and_add_link() {
    let ctx = crate::test_support::context();
    let (mut view, screen, _) = board_spot(&ctx);

    draw(&ctx, &mut view, right_click(screen));

    assert!(shows(&ctx, &mut view, PASTE_TEXT), "Paste is missing");
    assert!(
        shows(&ctx, &mut view, ADD_LINK_TEXT),
        "Add image link is missing"
    );
}

#[test]
fn add_image_link_in_the_board_menu_asks_at_the_clicked_point() {
    let ctx = crate::test_support::context();
    let (mut view, screen, at) = board_spot(&ctx);
    draw(&ctx, &mut view, right_click(screen));
    let row = text_rect(&ctx, &mut view, ADD_LINK_TEXT).center();

    draw(&ctx, &mut view, crate::test_support::click(row));

    assert_eq!(view.take_events(), [CanvasEvent::AskLink { at: Some(at) }]);
}

#[test]
fn paste_in_the_board_menu_pastes_at_the_clicked_point() {
    let ctx = crate::test_support::context();
    let (mut view, screen, at) = board_spot(&ctx);
    draw(&ctx, &mut view, right_click(screen));
    let row = text_rect(&ctx, &mut view, PASTE_TEXT).center();

    draw(&ctx, &mut view, crate::test_support::click(row));

    assert_eq!(
        view.take_events(),
        [CanvasEvent::PasteLink { at: Some(at) }]
    );
}

#[test]
fn a_right_click_on_an_image_opens_no_board_menu() {
    let ctx = crate::test_support::context();
    let texture = ctx.load_texture(
        "art",
        egui::ColorImage::filled([4, 4], egui::Color32::WHITE),
        egui::TextureOptions::NEAREST,
    );
    let mut view = open_view();
    view.set_images(vec![image_row(
        0.0,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        texture,
    )]);
    draw(&ctx, &mut view, Vec::new());
    let on_image = view.scene_to_screen([50.0, 40.0]);
    assert!(view.board_area.contains(on_image), "the image is on screen");

    draw(&ctx, &mut view, right_click(on_image));

    assert!(
        !shows(&ctx, &mut view, ADD_LINK_TEXT),
        "the menu opened on an image"
    );
}

#[test]
fn the_link_dialog_adds_its_prefilled_link_at_its_point() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    let url = "https://example.com/a.png";
    view.open_link_dialog(url.to_owned(), Some([10.0, 20.0]));
    // A new window measures itself in its first frame and paints from the
    // next.
    draw(&ctx, &mut view, Vec::new());
    let add = text_rect(&ctx, &mut view, "Add").center();

    draw(&ctx, &mut view, crate::test_support::click(add));

    assert_eq!(
        view.take_events(),
        [CanvasEvent::AddLink {
            url: url.to_owned(),
            at: Some([10.0, 20.0]),
        }]
    );
    assert!(!view.dialog_open(), "the dialog did not close");
}

#[test]
fn the_link_dialog_refuses_text_that_is_no_link() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    view.open_link_dialog("example.com/a.png".to_owned(), None);
    // Two frames: the field takes focus, then holds it for the Enter.
    draw(&ctx, &mut view, Vec::new());
    draw(&ctx, &mut view, Vec::new());

    let shapes = draw(&ctx, &mut view, vec![press(Key::Enter, Modifiers::NONE)]);

    assert!(
        painted(&shapes).iter().any(|(text, _)| text == NOT_A_LINK),
        "no reason shows"
    );
    assert_eq!(view.take_events(), []);
    assert!(view.dialog_open(), "the dialog closed on a refused link");
    assert!(
        ctx.memory(|memory| memory.has_focus(egui::Id::new(FIELD_ID))),
        "the field did not keep focus"
    );
}

#[test]
fn escape_closes_the_link_dialog_without_a_link() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    view.open_link_dialog("https://example.com/a.png".to_owned(), None);
    draw(&ctx, &mut view, Vec::new());

    draw(&ctx, &mut view, vec![press(Key::Escape, Modifiers::NONE)]);

    assert_eq!(view.take_events(), []);
    assert!(!view.dialog_open(), "the dialog did not close");
}

#[test]
fn a_paste_on_the_empty_board_asks_the_app_to_paste() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    draw(&ctx, &mut view, Vec::new());
    let centre = view.board_area.center();
    let at = view.point_to_scene(centre);

    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(centre),
            Event::Paste("https://example.com/a.png".to_owned()),
        ],
    );

    assert!(at.is_some(), "the empty board maps into the scene");
    assert_eq!(view.take_events(), [CanvasEvent::PasteLink { at }]);
}

#[test]
fn ctrl_v_on_the_board_asks_the_app_to_paste() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    // The first frame records the board area.
    draw(&ctx, &mut view, Vec::new());
    let centre = view.board_area.center();
    let paste = || vec![Event::Paste("https://example.com/a.png".to_owned())];

    let mut events = vec![Event::PointerMoved(centre)];
    events.extend(paste());
    draw(&ctx, &mut view, events);
    let at = view.point_to_scene(centre);
    assert!(at.is_some(), "the board centre maps into the scene");
    assert_eq!(view.take_events(), [CanvasEvent::PasteLink { at }]);

    // The pointer beside the board does not paste onto it.
    let mut events = vec![Event::PointerMoved(Pos2::new(10.0, 10.0))];
    events.extend(paste());
    draw(&ctx, &mut view, events);
    assert_eq!(view.take_events(), []);

    // A window over the board owns the keyboard, so the board does not paste.
    view.set_keys_blocked(true);
    let mut events = vec![Event::PointerMoved(centre)];
    events.extend(paste());
    draw(&ctx, &mut view, events);
    assert_eq!(view.take_events(), []);
}

#[test]
fn the_link_dialog_names_a_plain_http_link_as_the_reason() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    view.open_link_dialog("http://example.com/a.png".to_owned(), None);
    draw(&ctx, &mut view, Vec::new());
    draw(&ctx, &mut view, Vec::new());

    let shapes = draw(&ctx, &mut view, vec![press(Key::Enter, Modifiers::NONE)]);

    let painted = painted(&shapes);
    assert!(
        painted.iter().any(|(text, _)| text == PLAIN_HTTP),
        "no http reason shows"
    );
    assert!(!painted.iter().any(|(text, _)| text == NOT_A_LINK));
    assert_eq!(view.take_events(), []);
    assert!(view.dialog_open(), "the dialog closed on a refused link");
}
