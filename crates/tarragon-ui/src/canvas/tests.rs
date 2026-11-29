//! Tests for the Canvases workspace.

use std::path::PathBuf;

use egui::epaint::ClippedShape;
use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

use super::board::{MAX_ZOOM, MIN_ZOOM, content_bounds, scale_of};
use super::{CanvasEvent, CanvasImageRow, CanvasRow, CanvasView, LIST_WIDTH, SaveState};

/// One frame of the view. The shapes stay; the texture deltas are dropped
/// because the tests paint no images.
fn draw(ctx: &Context, view: &mut CanvasView, events: Vec<Event>) -> Vec<ClippedShape> {
    draw_in(ctx, view, vec2(1400.0, 900.0), events)
}

/// One frame of the view on a screen of `size` points.
fn draw_in(
    ctx: &Context,
    view: &mut CanvasView,
    size: egui::Vec2,
    events: Vec<Event>,
) -> Vec<ClippedShape> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let output = ctx.run_ui(input, |ui| view.show(ui));
    let shapes = output.shapes.clone();
    output.drop_without_applying_deltas();
    shapes
}

/// Every painted text with its rect.
fn painted(shapes: &[ClippedShape]) -> Vec<(String, Rect)> {
    fn collect(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                out.push((text.galley.job.text.clone(), text.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        collect(&clipped.shape, &mut out);
    }
    out
}

/// The rect of the painted `want` text.
fn text_rect(ctx: &Context, view: &mut CanvasView, want: &str) -> Rect {
    let shapes = draw(ctx, view, Vec::new());
    painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == want)
        .unwrap_or_else(|| panic!("no {want:?} painted"))
        .1
}

fn row(name: &str) -> CanvasRow {
    CanvasRow::new(
        PathBuf::from("/canvases").join(format!("{name}.tcanvas")),
        name.to_owned(),
        false,
    )
}

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Every image UV the frame paints: a plain image is a textured rect, a
/// rotated one a mesh.
fn image_uvs(shapes: &[ClippedShape]) -> Vec<Pos2> {
    fn collect(shape: &egui::epaint::Shape, out: &mut Vec<Pos2>) {
        match shape {
            egui::epaint::Shape::Mesh(mesh) => out.extend(mesh.vertices.iter().map(|v| v.uv)),
            egui::epaint::Shape::Rect(rect) => {
                if let Some(brush) = &rect.brush {
                    out.extend([brush.uv.min, brush.uv.max]);
                }
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        collect(&clipped.shape, &mut out);
    }
    out
}

fn image_row(rotation: f32, uv: Rect, texture: egui::TextureHandle) -> CanvasImageRow {
    CanvasImageRow {
        path: PathBuf::from("/refs/art.png"),
        rect: Rect::from_min_size(Pos2::ZERO, vec2(100.0, 80.0)),
        rotation,
        uv,
        missing: false,
        texture: Some(texture),
    }
}

#[test]
fn an_image_row_paints_its_texture_with_the_crop_uvs() {
    let ctx = crate::test_support::context();
    let texture = ctx.load_texture(
        "art",
        egui::ColorImage::filled([4, 4], egui::Color32::WHITE),
        egui::TextureOptions::NEAREST,
    );
    let uv = Rect::from_min_max(egui::pos2(0.125, 0.125), egui::pos2(0.375, 0.375));
    let mut view = CanvasView::new();
    view.set_images(vec![image_row(0.0, uv, texture)]);

    let shapes = draw(&ctx, &mut view, Vec::new());
    let uvs = image_uvs(&shapes);
    assert_eq!(uvs, [uv.min, uv.max]);
}

#[test]
fn a_rotated_image_row_paints_a_mesh_with_the_crop_uvs() {
    let ctx = crate::test_support::context();
    let texture = ctx.load_texture(
        "art",
        egui::ColorImage::filled([4, 4], egui::Color32::WHITE),
        egui::TextureOptions::NEAREST,
    );
    let uv = Rect::from_min_max(egui::pos2(0.125, 0.125), egui::pos2(0.375, 0.375));
    let mut view = CanvasView::new();
    view.set_images(vec![image_row(std::f32::consts::FRAC_PI_4, uv, texture)]);

    let shapes = draw(&ctx, &mut view, Vec::new());
    let uvs = image_uvs(&shapes);
    assert!(uvs.contains(&uv.min), "{uvs:?}");
    assert!(uvs.contains(&uv.max), "{uvs:?}");
}

#[test]
fn a_missing_image_shows_its_placeholder() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_images(vec![CanvasImageRow {
        path: PathBuf::from("/refs/gone.png"),
        rect: Rect::from_min_size(Pos2::ZERO, vec2(100.0, 80.0)),
        rotation: 0.0,
        uv: Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        missing: true,
        texture: None,
    }]);

    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        painted(&shapes).iter().any(|(text, _)| text == "Missing"),
        "no placeholder"
    );
}

#[test]
fn a_missing_image_hides_a_stale_texture() {
    let ctx = crate::test_support::context();
    let texture = ctx.load_texture(
        "art",
        egui::ColorImage::filled([4, 4], egui::Color32::WHITE),
        egui::TextureOptions::NEAREST,
    );
    let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let mut row = image_row(0.0, uv, texture);
    row.missing = true;
    let mut view = CanvasView::new();
    view.set_images(vec![row]);

    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(image_uvs(&shapes).is_empty(), "a stale texture painted");
    assert!(
        painted(&shapes).iter().any(|(text, _)| text == "Missing"),
        "no placeholder"
    );
}

#[test]
fn a_row_click_selects_the_canvas_and_asks_to_open_it() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Board"), row("Story")]);
    let at = text_rect(&ctx, &mut view, "Story").center();
    draw(&ctx, &mut view, crate::test_support::click(at));

    let wanted = PathBuf::from("/canvases/Story.tcanvas");
    assert_eq!(view.take_events(), [CanvasEvent::Open(wanted.clone())]);
    assert_eq!(view.selected(), Some(wanted.as_path()));
}

#[test]
fn the_new_button_asks_for_a_canvas() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    let at = text_rect(&ctx, &mut view, "+").center();
    draw(&ctx, &mut view, crate::test_support::click(at));
    assert_eq!(view.take_events(), [CanvasEvent::New]);
}

#[test]
fn a_missing_canvas_is_marked_in_the_list() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    let mut missing = row("Story");
    missing.missing = true;
    view.set_rows(vec![missing]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(
        texts.iter().any(|text| text == "Story (missing)"),
        "{texts:?}"
    );
}

#[test]
fn ctrl_one_shows_one_to_one_and_ctrl_zero_fits_the_board() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    draw(&ctx, &mut view, Vec::new());
    view.set_scene_rect(Rect::from_center_size(Pos2::ZERO, vec2(1000.0, 1000.0)));

    draw(&ctx, &mut view, vec![press(Key::Num1, Modifiers::COMMAND)]);
    draw(&ctx, &mut view, Vec::new());
    assert!((view.zoom() - 1.0).abs() < 0.01, "zoom {}", view.zoom());

    view.set_scene_rect(Rect::from_center_size(Pos2::ZERO, vec2(10.0, 10.0)));
    draw(&ctx, &mut view, vec![press(Key::Num0, Modifiers::COMMAND)]);
    draw(&ctx, &mut view, Vec::new());
    assert!(
        view.zoom() > MIN_ZOOM && view.zoom() < MAX_ZOOM,
        "zoom {}",
        view.zoom()
    );
    assert!(
        view.visible_scene().contains_rect(content_bounds()),
        "the fit shows the whole board: {:?}",
        view.visible_scene()
    );
}

#[test]
fn the_zoom_stays_inside_the_range() {
    let area = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0));
    let mut view = CanvasView::new();
    for _ in 0..40 {
        view.zoom_by(1.25, area);
    }
    assert!((scale_of(area, view.visible_scene()) - MAX_ZOOM).abs() < 1e-4);
    for _ in 0..80 {
        view.zoom_by(0.8, area);
    }
    assert!((scale_of(area, view.visible_scene()) - MIN_ZOOM).abs() < 1e-4);
}

#[test]
fn a_space_drag_pans_by_the_pointer_delta_in_scene_points() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    let start = Rect::from_center_size(Pos2::ZERO, vec2(1000.0, 700.0));
    view.set_scene_rect(start);
    let area = Rect::from_min_size(Pos2::new(LIST_WIDTH, 0.0), vec2(1140.0, 900.0));
    let scale = scale_of(area, start);
    let at = Pos2::new(700.0, 400.0);
    // The scene's response uses the previous frame's rect, so warm it up.
    draw(&ctx, &mut view, Vec::new());

    draw(
        &ctx,
        &mut view,
        vec![
            press(Key::Space, Modifiers::NONE),
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at + vec2(100.0, 0.0))],
    );

    let moved = view.visible_scene();
    let wanted = start.min.x - 100.0 / scale;
    assert!(
        (moved.min.x - wanted).abs() < 0.5,
        "the board pans by the pointer delta in scene points: {} against {wanted}",
        moved.min.x
    );
    assert!((moved.width() - start.width()).abs() < 1e-3);
}

#[test]
fn a_zoom_button_updates_the_label_in_the_same_frame() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    // The overlays are Areas, and an Area paints from its second frame.
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let at = painted(&shapes)
        .into_iter()
        .filter(|(text, rect)| text == "+" && rect.center().y > 400.0)
        .map(|(_, rect)| rect.center())
        .next()
        .expect("the zoom bar's plus is painted");
    let before = view.visible_scene().width();

    let shapes = draw(&ctx, &mut view, crate::test_support::click(at));
    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(view.visible_scene().width() < before, "the click zooms in");
    let wanted = format!("{:.0}%", view.zoom() * 100.0);
    assert!(
        texts.contains(&wanted),
        "the label shows the new zoom: {texts:?}"
    );
    assert!(ctx.has_requested_repaint(), "the board repaints next frame");
}

#[test]
fn a_resize_at_a_zoom_limit_keeps_the_zoom_inside_the_range() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    let first = Rect::from_min_size(Pos2::new(LIST_WIDTH, 0.0), vec2(1140.0, 900.0));
    view.set_scene_rect(Rect::from_center_size(Pos2::ZERO, first.size() / MAX_ZOOM));

    // A bigger window would derive 16x from the old scene; the scene clamps
    // its own rendering, so the stored zoom must clamp too.
    draw_in(&ctx, &mut view, vec2(2540.0, 1800.0), Vec::new());
    let grown = Rect::from_min_size(Pos2::new(LIST_WIDTH, 0.0), vec2(2280.0, 1800.0));
    assert!(
        (view.zoom() - MAX_ZOOM).abs() < 1e-4,
        "zoom {}",
        view.zoom()
    );
    assert!(
        (scale_of(grown, view.visible_scene()) - MAX_ZOOM).abs() < 1e-4,
        "scale {}",
        scale_of(grown, view.visible_scene())
    );

    // The same at the least zoom with a smaller window.
    view.set_scene_rect(Rect::from_center_size(Pos2::ZERO, first.size() / MIN_ZOOM));
    draw_in(&ctx, &mut view, vec2(830.0, 450.0), Vec::new());
    let shrunk = Rect::from_min_size(Pos2::new(LIST_WIDTH, 0.0), vec2(570.0, 450.0));
    assert!(
        (view.zoom() - MIN_ZOOM).abs() < 1e-4,
        "zoom {}",
        view.zoom()
    );
    assert!(
        (scale_of(shrunk, view.visible_scene()) - MIN_ZOOM).abs() < 1e-4,
        "scale {}",
        scale_of(shrunk, view.visible_scene())
    );
}

#[test]
fn the_save_state_labels_each_case() {
    assert_eq!(SaveState::None.label(), None);
    assert_eq!(SaveState::Saved.label(), Some("Saved"));
    assert_eq!(SaveState::Unsaved.label(), Some("Unsaved"));
    assert_eq!(SaveState::Saving.label(), Some("Saving"));
}

#[test]
fn the_zoom_bar_shows_the_zoom_percent() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    // The overlays are Areas, and an Area paints from its second frame.
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(texts.iter().any(|text| text.ends_with('%')), "{texts:?}");
    assert!(texts.iter().any(|text| text == "Fit"));
}
