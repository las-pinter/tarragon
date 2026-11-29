//! Tests for the Canvases workspace.

use std::path::PathBuf;

use egui::epaint::ClippedShape;
use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};

use super::board::{MAX_ZOOM, MIN_ZOOM, content_bounds, scale_of};
use super::{
    CanvasEvent, CanvasImageRow, CanvasRow, CanvasView, ItemTransform, LIST_WIDTH, SaveState,
    StripItem,
};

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
        item: 0,
        path: PathBuf::from("/refs/art.png"),
        rect: Rect::from_min_size(Pos2::ZERO, vec2(100.0, 80.0)),
        rotation,
        uv,
        missing: false,
        failed: false,
        locked: false,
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
        item: 0,
        path: PathBuf::from("/refs/gone.png"),
        rect: Rect::from_min_size(Pos2::ZERO, vec2(100.0, 80.0)),
        rotation: 0.0,
        uv: Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        missing: true,
        failed: false,
        locked: false,
        texture: None,
    }]);

    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        painted(&shapes).iter().any(|(text, _)| text == "Missing"),
        "no placeholder"
    );
}

#[test]
fn a_missing_row_shows_a_relink_button_that_reports_the_item() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_images(vec![CanvasImageRow {
        item: 3,
        path: PathBuf::from("/refs/gone.png"),
        rect: Rect::from_min_size(Pos2::ZERO, vec2(120.0, 90.0)),
        rotation: 0.0,
        uv: Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        missing: true,
        failed: false,
        locked: false,
        texture: None,
    }]);
    // The scene layout settles over a frame.
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let at = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == "Relink")
        .expect("the placeholder shows the Relink button")
        .1
        .center();
    draw(&ctx, &mut view, crate::test_support::click(at));
    assert_eq!(view.take_events(), [CanvasEvent::Relink(3)]);
}

#[test]
fn a_failed_row_offers_the_relink_button_too() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_images(vec![CanvasImageRow {
        item: 5,
        path: PathBuf::from("/refs/broken.png"),
        rect: Rect::from_min_size(Pos2::ZERO, vec2(120.0, 90.0)),
        rotation: 0.0,
        uv: Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        missing: false,
        failed: true,
        locked: false,
        texture: None,
    }]);
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(texts.iter().any(|text| text == "Can't load"), "{texts:?}");
    let at = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == "Relink")
        .expect("the failed row shows the Relink button")
        .1
        .center();
    draw(&ctx, &mut view, crate::test_support::click(at));
    assert_eq!(view.take_events(), [CanvasEvent::Relink(5)]);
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

/// A strip of `cells` items, the first one textured.
fn strip(ctx: &Context, cells: usize) -> Vec<StripItem> {
    let texture = ctx.load_texture(
        "cell",
        egui::ColorImage::filled([4, 4], egui::Color32::WHITE),
        egui::TextureOptions::NEAREST,
    );
    (0..cells)
        .map(|index| StripItem {
            path: PathBuf::from(format!("/refs/{index}.png")),
            texture: if index == 0 {
                Some(texture.clone())
            } else {
                None
            },
        })
        .collect()
}

/// Open the strip's folder menu and click `entry` in it.
fn strip_menu(ctx: &Context, view: &mut CanvasView, folder: &str, entry: &str) {
    draw(ctx, view, Vec::new());
    let at = text_rect(ctx, view, folder).center();
    draw(ctx, view, crate::test_support::click(at));
    // The popup paints from the frame after it opens.
    let shapes = draw(ctx, view, Vec::new());
    let at = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == entry)
        .unwrap_or_else(|| panic!("the menu holds {entry:?}"))
        .1
        .center();
    draw(ctx, view, crate::test_support::click(at));
}

#[test]
fn the_strip_paints_its_textured_cells_and_keeps_them_visible() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_rows(vec![row("Board")]);
    view.set_strip(strip(&ctx, 2));

    let shapes = draw(&ctx, &mut view, Vec::new());
    // A shared scroll-area id makes egui paint its clash warning ("First use
    // of ScrollArea ID ...") into the frame.
    assert!(
        !painted(&shapes)
            .iter()
            .any(|(text, _)| text.contains("ScrollArea")),
        "the list and the strip keep separate scroll states"
    );
    let visible = view.visible_strip_paths();
    assert!(
        visible.contains(&PathBuf::from("/refs/0.png")),
        "{visible:?}"
    );
    assert!(
        visible.contains(&PathBuf::from("/refs/1.png")),
        "{visible:?}"
    );
    assert_eq!(
        image_uvs(&shapes),
        [Pos2::ZERO, Pos2::new(1.0, 1.0)],
        "the textured cell paints its whole image"
    );
}

#[test]
fn the_strip_menu_asks_for_a_folder() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_strip_folder(Some(PathBuf::from("/refs/sketches")), false);
    draw(&ctx, &mut view, Vec::new());
    let at = text_rect(&ctx, &mut view, "sketches").center();
    draw(&ctx, &mut view, crate::test_support::click(at));
    let shapes = draw(&ctx, &mut view, Vec::new());
    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(
        texts.iter().any(|text| text == "Choose folder…"),
        "{texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Follow the Gallery"),
        "the follow entry shows only after a pick: {texts:?}"
    );

    let at = painted(&shapes)
        .into_iter()
        .find(|(text, _)| text == "Choose folder…")
        .expect("the folder entry")
        .1
        .center();
    draw(&ctx, &mut view, crate::test_support::click(at));
    assert_eq!(view.take_events(), [CanvasEvent::PickStripFolder]);
}

#[test]
fn the_strip_menu_follows_the_gallery_again() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_strip_folder(Some(PathBuf::from("/refs/sketches")), true);
    strip_menu(&ctx, &mut view, "sketches", "Follow the Gallery");
    assert_eq!(view.take_events(), [CanvasEvent::FollowGallery]);
}

#[test]
fn a_screen_point_maps_to_its_scene_point() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_scene_rect(Rect::from_center_size(Pos2::ZERO, vec2(1000.0, 700.0)));
    // The board fills the screen right of the list; its scale is the smaller
    // of the two axis ratios, 1140/1000, so one scene point is 1.14 points.
    draw(&ctx, &mut view, Vec::new());
    assert!((view.zoom() - 1.14).abs() < 1e-3, "zoom {}", view.zoom());

    let centre = view
        .point_to_scene(Pos2::new(830.0, 450.0))
        .expect("the board holds its centre");
    assert!(centre[0].abs() < 0.5 && centre[1].abs() < 0.5, "{centre:?}");

    let corner = view
        .point_to_scene(Pos2::new(830.0 + 114.0, 450.0 + 57.0))
        .expect("the board holds the point");
    assert!((corner[0] - 100.0).abs() < 1.0, "{corner:?}");
    assert!((corner[1] - 50.0).abs() < 1.0, "{corner:?}");

    assert!(view.point_to_scene(Pos2::new(10.0, 10.0)).is_none());
}

#[test]
fn a_strip_drag_released_over_the_board_reports_the_scene_point() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_strip(strip(&ctx, 1));
    // The first frame records the strip cells and the board area.
    draw(&ctx, &mut view, Vec::new());
    let from = view.strip_rect(0).center();
    let to = Pos2::new(LIST_WIDTH.midpoint(1400.0), 450.0);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };

    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(from), button(from, true)],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(from + vec2(20.0, 20.0))],
    );
    let expected = view.point_to_scene(to).expect("the board holds the point");
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(to), button(to, false)],
    );

    let events = view.take_events();
    let [CanvasEvent::DropImages { paths, at }] = events.as_slice() else {
        panic!("expected one drop, got {events:?}");
    };
    assert_eq!(paths, &[PathBuf::from("/refs/0.png")]);
    assert!(
        (at[0] - expected[0]).abs() < 0.5,
        "{at:?} against {expected:?}"
    );
    assert!(
        (at[1] - expected[1]).abs() < 0.5,
        "{at:?} against {expected:?}"
    );
}

#[test]
fn a_strip_drag_released_beside_the_board_reports_nothing() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_strip(strip(&ctx, 1));
    draw(&ctx, &mut view, Vec::new());
    let from = view.strip_rect(0).center();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };

    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(from), button(from, true)],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(from + vec2(20.0, 20.0))],
    );
    let beside = Pos2::new(10.0, 10.0);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(beside), button(beside, false)],
    );

    assert!(
        view.take_events().is_empty(),
        "a drop outside the board is lost"
    );
}

#[test]
fn the_workspace_shows_its_notice_line() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_notice(Some("That file cannot be shown".to_owned()));
    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        painted(&shapes)
            .iter()
            .any(|(text, _)| text == "That file cannot be shown"),
        "the notice is painted"
    );

    view.set_notice(None);
    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        !painted(&shapes)
            .iter()
            .any(|(text, _)| text == "That file cannot be shown"),
        "a cleared notice is gone"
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

/// An image row at a scene rect, with no texture.
fn selectable_row(item: usize, min: [f32; 2], size: [f32; 2]) -> CanvasImageRow {
    CanvasImageRow {
        item,
        path: PathBuf::from(format!("/refs/{item}.png")),
        rect: Rect::from_min_size(Pos2::new(min[0], min[1]), vec2(size[0], size[1])),
        rotation: 0.0,
        uv: Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        missing: false,
        failed: false,
        locked: false,
        texture: None,
    }
}

/// The screen point of a scene point, from the last frame's mapping.
fn screen_of(view: &CanvasView, scene: [f32; 2]) -> Pos2 {
    let zoom = view.zoom.max(f32::EPSILON);
    let centre = view.scene.center();
    let area = view.board_area.center();
    Pos2::new(
        area.x + (scene[0] - centre.x) * zoom,
        area.y + (scene[1] - centre.y) * zoom,
    )
}

fn primary(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

#[test]
fn a_click_on_an_item_selects_it() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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

/// An image row at a scene rect with a rotation and a chosen file name.
fn rotated_row(
    item: usize,
    name: &str,
    min: [f32; 2],
    size: [f32; 2],
    rotation: f32,
) -> CanvasImageRow {
    CanvasImageRow {
        item,
        path: PathBuf::from(format!("/refs/{name}")),
        rect: Rect::from_min_size(Pos2::new(min[0], min[1]), vec2(size[0], size[1])),
        rotation,
        uv: Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        missing: false,
        failed: false,
        locked: false,
        texture: None,
    }
}

#[test]
fn a_single_selection_paints_the_info_chip() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
    view.set_images(vec![rotated_row(
        0,
        "art.png",
        [0.0, 0.0],
        [100.0, 80.0],
        0.0,
    )]);
    view.set_selection(&[0]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    let texts: Vec<String> = painted(&shapes).into_iter().map(|(text, _)| text).collect();
    assert!(
        texts.iter().any(|text| text == "art.png  100 × 80"),
        "{texts:?}"
    );
}

#[test]
fn a_space_held_drag_selects_nothing() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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

/// Press at `from`, drag to `to`, and release, one frame each.
fn drag(ctx: &Context, view: &mut CanvasView, from: Pos2, to: Pos2) {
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

/// The items of the first transform event, if one fired.
fn transform_event(events: &[CanvasEvent]) -> Option<Vec<ItemTransform>> {
    events.iter().find_map(|event| match event {
        CanvasEvent::TransformItems(items) => Some(items.clone()),
        _ => None,
    })
}

#[test]
fn dragging_a_selected_item_moves_it() {
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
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
fn a_locked_item_does_not_move() {
    let mut row = selectable_row(0, [0.0, 0.0], [100.0, 80.0]);
    row.locked = true;
    let ctx = crate::test_support::context();
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    let mut view = CanvasView::new();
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
    use super::gesture::Gesture;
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
    use super::gesture::Gesture;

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
    let mut view = CanvasView::new();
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
