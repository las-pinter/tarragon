//! The composition tests: how the items reach the pixels.

use eframe::egui::{Rect, pos2, vec2};
use image::{Rgba, RgbaImage};

use super::{compose_images, four_colours, image_scene, pixel, quadrants, text_context};
use crate::app::canvases::export::{Scene, SceneItem, scene_bounds};

#[test]
fn the_board_colour_fills_what_no_item_covers() {
    let (scene, images) = image_scene(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(2.0, 2.0)),
        0.0,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        four_colours(),
    );
    let image = compose_images(&scene, &images, &text_context());
    assert_eq!(image.width(), 2);
    assert_eq!(image.height(), 2);
    assert_eq!(pixel(&image, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&image, 1, 1), [255, 255, 255, 255]);
}

#[test]
fn a_flipped_crop_samples_the_other_corner() {
    // The uv swaps the columns: red now sits on the right.
    let (scene, images) = image_scene(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(2.0, 2.0)),
        0.0,
        Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0)),
        four_colours(),
    );
    let image = compose_images(&scene, &images, &text_context());
    assert_eq!(pixel(&image, 0, 0), [0, 255, 0, 255]);
    assert_eq!(pixel(&image, 1, 0), [255, 0, 0, 255]);
}

#[test]
fn a_crop_window_with_a_non_zero_origin_samples_its_centre() {
    // The uv keeps the middle half of the source, so each output pixel shows
    // the inner corner of its quadrant.
    let (scene, images) = image_scene(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(2.0, 2.0)),
        0.0,
        Rect::from_min_max(pos2(0.25, 0.25), pos2(0.75, 0.75)),
        quadrants(),
    );
    let image = compose_images(&scene, &images, &text_context());
    assert_eq!(pixel(&image, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&image, 1, 0), [0, 255, 0, 255]);
    assert_eq!(pixel(&image, 0, 1), [0, 0, 255, 255]);
    assert_eq!(pixel(&image, 1, 1), [255, 255, 255, 255]);
}

#[test]
fn a_fractional_edge_blends_the_source_with_the_board() {
    // A 20.5 pt wide image leaves the last pixel column half covered, so the
    // edge pixel is a 50% blend of the white source over the board colour,
    // not the source at full strength.
    let (scene, images) = image_scene(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(20.5, 20.0)),
        0.0,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        RgbaImage::from_pixel(4, 4, Rgba([255, 255, 255, 255])),
    );
    let image = compose_images(&scene, &images, &text_context());
    assert_eq!(image.width(), 21);
    let edge = pixel(&image, 20, 10);
    let expected = [139, 138, 141, 255];
    for (got, want) in edge.iter().zip(expected) {
        assert!(
            got.abs_diff(want) <= 1,
            "the edge pixel blends the source with the board: {edge:?}"
        );
    }
    assert_eq!(pixel(&image, 10, 10), [255, 255, 255, 255]);
}

#[test]
fn an_image_without_pixels_paints_the_placeholder_frame() {
    let (scene, _) = image_scene(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(20.0, 20.0)),
        0.0,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        four_colours(),
    );
    let image = compose_images(&scene, &[None], &text_context());
    let center = pixel(&image, 10, 10);
    assert_eq!(center, tarragon_ui::tokens::BG_TERTIARY.to_array());
}

#[test]
fn a_rotated_image_leaves_its_turned_corners_empty() {
    let (scene, images) = image_scene(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0)),
        std::f32::consts::FRAC_PI_4,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 255])),
    );
    let image = compose_images(&scene, &images, &text_context());
    // The turned square's corners lie outside the original frame.
    assert_eq!(
        pixel(&image, 0, 0),
        tarragon_ui::tokens::BG_PRIMARY.to_array()
    );
}

#[test]
fn a_stroke_paints_on_its_line() {
    let item = SceneItem::Stroke {
        ink: tarragon_ui::tokens::CORAL_BRIGHT,
        width: 2.0,
        points: vec![[0.0, 10.0], [20.0, 10.0]],
    };
    let bounds = scene_bounds(std::slice::from_ref(&item)).expect("the stroke has bounds");
    let scene = Scene {
        items: vec![item],
        bounds,
        scale: 1.0,
    };
    let image = compose_images(&scene, &[], &text_context());
    // The bounds start at y = 9, so the line sits on row 1.
    let color = pixel(&image, 10, 1);
    assert_ne!(color, tarragon_ui::tokens::BG_PRIMARY.to_array());
}

#[test]
fn the_export_writes_through_a_temp_file() {
    let dir =
        std::env::temp_dir().join(format!("trg-export-{}", tarragon_core::testing::run_tag()));
    std::fs::create_dir_all(&dir).expect("create the folder");
    let destination = dir.join("out.png");
    let (scene, images) = image_scene(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(4.0, 4.0)),
        0.0,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        four_colours(),
    );
    let image = compose_images(&scene, &images, &text_context());
    crate::app::canvases::export::render::save(&image, &destination).expect("the save works");
    assert!(destination.is_file());
    let left: Vec<_> = std::fs::read_dir(&dir)
        .expect("the folder reads")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains("export"))
        .collect();
    assert!(left.is_empty(), "no temp file stays");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_label_wraps_at_its_frame_as_the_board_paints_it() {
    // At 24 points one line stands about 30 points tall; a frame 70 wide
    // breaks "Hello wide world" onto three lines.
    let item = SceneItem::Text {
        rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(70.0, 100.0)),
        text: "Hello wide world".to_owned(),
        points: 24.0,
        ink: tarragon_ui::tokens::TEXT_PRIMARY,
    };
    let bounds = scene_bounds(std::slice::from_ref(&item)).expect("the label has bounds");
    let scene = Scene {
        items: vec![item],
        bounds,
        scale: 1.0,
    };

    let image = compose_images(&scene, &[], &text_context());

    let board = tarragon_ui::tokens::BG_PRIMARY.to_array();
    let below_first_line =
        (40..image.height()).any(|y| (0..image.width()).any(|x| pixel(&image, x, y) != board));
    assert!(below_first_line, "the label stayed on one line");
}
