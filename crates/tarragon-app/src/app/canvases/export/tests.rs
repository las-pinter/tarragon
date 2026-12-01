//! Tests for the PNG export: the plan, the composition, and the golden image.

use std::time::{Duration, Instant};

use eframe::egui::{Context, Rect, pos2, vec2};
use image::{Rgba, RgbaImage};

use super::render::compose;
use super::{Scene, SceneImage, SceneItem, scene_bounds};
use crate::app::preview_tests::Rig;

/// The committed golden of the full export at scale 1.
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/canvas/export-golden.png"
);
/// How long a test waits for the export thread.
const WAIT: Duration = Duration::from_secs(20);

/// A context with the app's fonts, as the board lays text out.
fn text_context() -> Context {
    let ctx = Context::default();
    tarragon_ui::install(&ctx);
    tarragon_ui::apply_theme(&ctx);
    ctx.set_pixels_per_point(1.0);
    // The fonts exist only after the first pass. No renderer takes the
    // texture deltas, so mark them applied.
    let mut output = ctx.run_ui(eframe::egui::RawInput::default(), |_| {});
    output.textures_delta.clear();
    ctx
}

/// Compose with the test's decoded images.
fn compose_images(scene: &Scene, images: &[Option<RgbaImage>], ctx: &Context) -> RgbaImage {
    compose(scene, ctx, |index| images.get(index).and_then(Clone::clone))
}

/// A scene of one image at `rect`, with `pixels` as its source.
fn image_scene(
    rect: Rect,
    rotation: f32,
    uv: Rect,
    pixels: RgbaImage,
) -> (Scene, Vec<Option<RgbaImage>>) {
    let item = SceneItem::Image(SceneImage {
        rect,
        rotation,
        uv,
        source: None,
    });
    let bounds = scene_bounds(std::slice::from_ref(&item)).expect("the image has bounds");
    (
        Scene {
            items: vec![item],
            bounds,
            scale: 1.0,
        },
        vec![Some(pixels)],
    )
}

/// A small source image: red, green on the top row, blue, white on the bottom.
fn four_colours() -> RgbaImage {
    let mut image = RgbaImage::new(2, 2);
    image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    image.put_pixel(1, 0, Rgba([0, 255, 0, 255]));
    image.put_pixel(0, 1, Rgba([0, 0, 255, 255]));
    image.put_pixel(1, 1, Rgba([255, 255, 255, 255]));
    image
}

/// A 4x4 source: each 2x2 quadrant one colour, so a crop into the middle
/// samples the inner corner of every quadrant.
fn quadrants() -> RgbaImage {
    let mut image = RgbaImage::new(4, 4);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        *pixel = match (x < 2, y < 2) {
            (true, true) => Rgba([255, 0, 0, 255]),
            (false, true) => Rgba([0, 255, 0, 255]),
            (true, false) => Rgba([0, 0, 255, 255]),
            (false, false) => Rgba([255, 255, 255, 255]),
        };
    }
    image
}

/// The colour at one pixel of the composed image.
fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    image.get_pixel(x, y).0
}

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
fn the_selection_limits_the_export() {
    use tarragon_canvas::{Item, ItemKind, Transform};

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [10.0, 10.0]),
                locked: false,
                kind: ItemKind::Text {
                    text: "One".to_owned(),
                    size: tarragon_canvas::TextSize::S,
                    ink: tarragon_canvas::Ink {
                        rgba: [255, 255, 255, 255],
                    },
                },
            });
            canvas.items.push(Item {
                transform: Transform::new([100.0, 0.0], [10.0, 10.0]),
                locked: false,
                kind: ItemKind::Text {
                    text: "Two".to_owned(),
                    size: tarragon_canvas::TextSize::S,
                    ink: tarragon_canvas::Ink {
                        rgba: [255, 255, 255, 255],
                    },
                },
            });
        });
    }
    rig.app.canvas_selection = vec![1];
    let scene = rig.app.export_scene(1.0).expect("the selection exports");
    assert_eq!(scene.items.len(), 1);
    assert_eq!(scene.bounds.min.x, 100.0);

    rig.app.canvas_selection.clear();
    let scene = rig.app.export_scene(1.0).expect("the board exports");
    assert_eq!(scene.items.len(), 2);
}

#[test]
fn an_empty_board_exports_nothing() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    assert_eq!(
        rig.app.export_scene(1.0).map(|_| ()),
        Err(super::Stop::Empty)
    );
}

#[test]
fn a_board_over_the_pixel_cap_is_refused() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(tarragon_canvas::Item {
                transform: tarragon_canvas::Transform::new([0.0, 0.0], [10_000.0, 10_000.0]),
                locked: false,
                kind: tarragon_canvas::ItemKind::Rect {
                    ink: tarragon_canvas::Ink {
                        rgba: [255, 0, 0, 255],
                    },
                    width: 2.0,
                },
            });
        });
    }
    let scene = rig.app.export_scene(1.0).expect("the plan builds");
    assert!(!scene.within_cap());
}

#[test]
fn the_export_thread_writes_a_png() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(tarragon_canvas::Item {
                transform: tarragon_canvas::Transform::new([0.0, 0.0], [40.0, 30.0]),
                locked: false,
                kind: tarragon_canvas::ItemKind::Rect {
                    ink: tarragon_canvas::Ink {
                        rgba: [255, 0, 0, 255],
                    },
                    width: 2.0,
                },
            });
        });
    }
    let destination = rig.dir.0.join("board.png");
    let ctx = text_context();
    let scene = rig.app.export_scene(1.0).expect("the plan builds");
    rig.app.canvas_export_pending = Some(super::Pending { scene });
    rig.app.start_canvas_export(&ctx, destination.clone());

    let start = Instant::now();
    loop {
        rig.app.poll_canvas_export(&ctx);
        if rig.app.canvas_export.is_none() && destination.is_file() {
            break;
        }
        assert!(start.elapsed() < WAIT, "the export does not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    let written = image::open(&destination).expect("the PNG decodes");
    assert!(written.width() > 0);
}

#[test]
fn the_export_name_replaces_the_canvas_extension() {
    assert_eq!(
        super::export_name(std::path::Path::new("/canvases/Forest spirits.tcanvas")),
        "Forest spirits.png"
    );
    assert_eq!(
        super::export_name(std::path::Path::new("/canvases/Board.v2.tcanvas")),
        "Board.v2.png"
    );
}

/// The golden scene: one image, a label, a note, a stroke, an arrow, a line,
/// and a rectangle, so every paint path shows.
fn golden_scene() -> (Scene, Vec<Option<RgbaImage>>) {
    use tarragon_ui::tokens;

    let items = vec![
        SceneItem::Image(SceneImage {
            rect: Rect::from_min_size(pos2(8.0, 8.0), vec2(48.0, 32.0)),
            rotation: 0.0,
            uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            source: None,
        }),
        SceneItem::Text {
            rect: Rect::from_min_size(pos2(64.0, 8.0), vec2(120.0, 20.0)),
            text: "Canvas".to_owned(),
            points: 16.0,
            ink: tokens::CORAL_BRIGHT,
        },
        SceneItem::Sticky {
            rect: Rect::from_min_size(pos2(8.0, 48.0), vec2(96.0, 64.0)),
            text: "Keep".to_owned(),
            ink: tokens::AMBER_ACCENT,
        },
        SceneItem::Stroke {
            ink: tokens::CORAL_BRIGHT,
            width: 2.0,
            points: vec![[120.0, 60.0], [150.0, 80.0], [180.0, 56.0]],
        },
        SceneItem::Arrow {
            ink: tokens::BUCKET_BLUE,
            width: 2.0,
            from: [120.0, 96.0],
            to: [184.0, 72.0],
        },
        SceneItem::Line {
            ink: tokens::TEXT_PRIMARY,
            width: 2.0,
            from: [8.0, 120.0],
            to: [96.0, 132.0],
        },
        SceneItem::Rect {
            ink: tokens::TEXT_SECONDARY,
            width: 2.0,
            rect: Rect::from_min_size(pos2(120.0, 8.0), vec2(72.0, 40.0)),
        },
    ];
    let bounds = scene_bounds(&items).expect("the scene has bounds");
    let scene = Scene {
        items,
        bounds,
        scale: 1.0,
    };
    let mut source = RgbaImage::new(8, 6);
    for (x, y, pixel) in source.enumerate_pixels_mut() {
        *pixel = if (x + y) % 2 == 0 {
            Rgba([220, 90, 60, 255])
        } else {
            Rgba([60, 90, 220, 255])
        };
    }
    (scene, vec![Some(source)])
}

/// Rewrite the golden after a renderer change:
/// `cargo nextest run -p tarragon-app write_the_golden --run-ignored only`
#[test]
#[ignore = "rewrites the committed golden"]
fn write_the_golden() {
    let (scene, images) = golden_scene();
    let image = compose_images(&scene, &images, &text_context());
    let path = std::path::Path::new(GOLDEN);
    std::fs::create_dir_all(path.parent().expect("the fixture folder")).expect("create the folder");
    image.save(path).expect("write the golden");
}

#[test]
#[cfg_attr(
    not(target_os = "linux"),
    ignore = "the golden image is compared on Linux"
)]
fn the_golden_export_matches() {
    let (scene, images) = golden_scene();
    let image = compose_images(&scene, &images, &text_context());
    let golden = image::open(GOLDEN).expect("the golden decodes").to_rgba8();
    assert_eq!(image.dimensions(), golden.dimensions(), "the golden size");
    let differing: Vec<_> = image
        .as_raw()
        .iter()
        .zip(golden.as_raw())
        .enumerate()
        .filter(|(_, (got, want))| got != want)
        .take(12)
        .map(|(index, (got, want))| {
            let x = index as u32 / 4 % image.width();
            let y = index as u32 / 4 / image.width();
            (x, y, index % 4, *got, *want)
        })
        .collect();
    assert!(
        differing.is_empty(),
        "the export differs from the golden at {differing:?} (x, y, channel, got, want); \
         rewrite it with write_the_golden"
    );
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
    super::render::save(&image, &destination).expect("the save works");
    assert!(destination.is_file());
    let left: Vec<_> = std::fs::read_dir(&dir)
        .expect("the folder reads")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains("export"))
        .collect();
    assert!(left.is_empty(), "no temp file stays");
    std::fs::remove_dir_all(&dir).ok();
}
