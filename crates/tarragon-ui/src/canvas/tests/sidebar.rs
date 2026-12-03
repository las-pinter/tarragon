//! The Canvases sidebar: the resizable panel, the splitter, the folder
//! button, and the thumbnails fitted in square cells.

use std::path::PathBuf;

use egui::epaint::{ClippedShape, Shape};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, Rect, vec2};

use super::{CanvasView, LIST_WIDTH, StripItem, draw, open_view, painted, row, strip};
use crate::canvas::strip::grid_columns;

/// Press at `from`, move to `to` over two frames, and let go.
fn drag(ctx: &Context, view: &mut CanvasView, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    draw(ctx, view, vec![Event::PointerMoved(from)]);
    draw(ctx, view, vec![button(from, true)]);
    draw(ctx, view, vec![Event::PointerMoved(from.lerp(to, 0.5))]);
    draw(ctx, view, vec![Event::PointerMoved(to)]);
    draw(ctx, view, vec![button(to, false)]);
    draw(ctx, view, Vec::new());
}

/// The rects of every textured rect painted in a frame.
fn image_rects(shapes: &[ClippedShape]) -> Vec<Rect> {
    fn walk(shape: &Shape, out: &mut Vec<Rect>) {
        match shape {
            Shape::Rect(rect) if rect.brush.is_some() => out.push(rect.rect),
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

#[test]
fn the_columns_follow_the_strip_width() {
    // 236 points hold three 72-point cells and two 6-point gaps, not four.
    let (columns, cell) = grid_columns(236.0);
    assert_eq!(columns, 3);
    assert!((cell - 224.0 / 3.0).abs() < 0.01, "{cell}");
    // 400 points hold five: 5 * 72 + 4 * 6 = 384.
    assert_eq!(grid_columns(400.0).0, 5);
    assert_eq!(grid_columns(10.0).0, 1, "a narrow strip still shows one");
}

#[test]
fn a_wide_thumbnail_is_letterboxed_in_its_square_cell() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    let texture = ctx.load_texture(
        "wide",
        egui::ColorImage::filled([40, 20], egui::Color32::WHITE),
        egui::TextureOptions::NEAREST,
    );
    view.set_strip(vec![StripItem {
        path: PathBuf::from("/refs/wide.png"),
        texture: Some(texture),
    }]);
    draw(&ctx, &mut view, Vec::new());

    let shapes = draw(&ctx, &mut view, Vec::new());

    let cell = view.strip_rect(0);
    let [image] = image_rects(&shapes)[..] else {
        panic!("one thumbnail paints");
    };
    assert!(
        (image.width() - cell.width()).abs() < 0.5,
        "{image:?} in {cell:?}"
    );
    assert!(
        (image.height() - cell.height() / 2.0).abs() < 0.5,
        "{image:?} in {cell:?}"
    );
    assert!(
        (image.center() - cell.center()).length() < 0.5,
        "{image:?} in {cell:?}"
    );
}

#[test]
fn dragging_the_splitter_moves_the_strip() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    view.set_rows(vec![row("Board")]);
    view.set_strip(strip(&ctx, 1));
    draw(&ctx, &mut view, Vec::new());
    let before = view.strip_rect(0).top();
    let images = painted(&draw(&ctx, &mut view, Vec::new()))
        .into_iter()
        .find(|(text, _)| text == "IMAGES")
        .expect("the strip header")
        .1;
    // The grip sits in the bar just above the strip header.
    let grip = Pos2::new(LIST_WIDTH / 2.0, images.top() - 8.0);

    drag(&ctx, &mut view, grip, grip + vec2(0.0, 120.0));

    let moved = view.strip_rect(0).top() - before;
    assert!((moved - 120.0).abs() < 2.0, "the strip moved {moved}");
}

#[test]
fn dragging_the_sidebar_edge_widens_it() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    draw(&ctx, &mut view, Vec::new());
    let before = view.board_area.left();
    // Just inside the edge: the board takes a press on its own side.
    let edge = Pos2::new(before - 2.0, 450.0);

    drag(&ctx, &mut view, edge, edge + vec2(100.0, 0.0));

    // The edge follows the pointer.
    let left = view.board_area.left();
    assert!(
        (left - (edge.x + 100.0)).abs() < 1.0,
        "the board starts at {left}"
    );
}

#[test]
fn the_folder_button_opens_its_menu_from_its_far_end() {
    let ctx = crate::test_support::context();
    let mut view = open_view();
    view.set_strip_folder(Some(PathBuf::from("/refs/sketches")), false);
    let name = painted(&draw(&ctx, &mut view, Vec::new()))
        .into_iter()
        .find(|(text, _)| text == "sketches")
        .expect("the folder name")
        .1;
    // Far right of the button, well past the name.
    let end = Pos2::new(LIST_WIDTH - 24.0, name.center().y);

    draw(&ctx, &mut view, crate::test_support::click(end));

    let texts: Vec<String> = painted(&draw(&ctx, &mut view, Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        texts.iter().any(|text| text == "Choose folder…"),
        "{texts:?}"
    );
}
