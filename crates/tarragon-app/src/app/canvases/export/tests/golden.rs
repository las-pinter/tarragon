//! The golden export: every item kind planned from a document, so the
//! document-to-scene mapping is part of the comparison.

use std::path::Path;

use eframe::egui::Color32;
use image::{Rgba, RgbaImage};
use tarragon_canvas::{ImageSource, Ink, Item, ItemKind, TextSize, Transform};
use tarragon_ui::tokens;

use super::{compose_images, text_context};
use crate::app::canvases::export::Scene;
use crate::app::preview_tests::Rig;

/// The committed golden of the full export at scale 1.
const GOLDEN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/canvas/export-golden.png"
);

/// An image item that paints from the file at `source`.
fn image_item(source: &Path, transform: Transform) -> Item {
    Item {
        transform,
        locked: false,
        kind: ItemKind::Image {
            source: ImageSource::Path {
                path: source.to_string_lossy().into_owned(),
            },
        },
    }
}

/// The golden scene: one image, a label, a note, a stroke, an arrow, a line,
/// and a rectangle, planned from a document so every paint path and the
/// mapping show.
fn golden_scene() -> (Scene, Vec<Option<RgbaImage>>) {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let source = rig.dir.0.join("golden-source.png");
    RgbaImage::new(8, 6)
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source");
    let ink = |color: Color32| Ink {
        rgba: color.to_array(),
    };
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(image_item(
                &source,
                Transform::new([8.0, 8.0], [48.0, 32.0]),
            ));
            canvas.items.push(Item {
                transform: Transform::new([64.0, 8.0], [120.0, 20.0]),
                locked: false,
                kind: ItemKind::Text {
                    text: "Canvas".to_owned(),
                    size: TextSize::S,
                    ink: ink(tokens::CORAL_BRIGHT),
                },
            });
            canvas.items.push(Item {
                transform: Transform::new([8.0, 48.0], [96.0, 64.0]),
                locked: false,
                kind: ItemKind::Sticky {
                    text: "Keep".to_owned(),
                    ink: ink(tokens::AMBER_ACCENT),
                },
            });
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [0.0, 0.0]),
                locked: false,
                kind: ItemKind::Stroke {
                    ink: ink(tokens::CORAL_BRIGHT),
                    width: 2.0,
                    points: vec![[120.0, 60.0], [150.0, 80.0], [180.0, 56.0]],
                },
            });
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [0.0, 0.0]),
                locked: false,
                kind: ItemKind::Arrow {
                    ink: ink(tokens::BUCKET_BLUE),
                    width: 2.0,
                    from: [120.0, 96.0],
                    to: [184.0, 72.0],
                },
            });
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [0.0, 0.0]),
                locked: false,
                kind: ItemKind::Line {
                    ink: ink(tokens::TEXT_PRIMARY),
                    width: 2.0,
                    from: [8.0, 120.0],
                    to: [96.0, 132.0],
                },
            });
            canvas.items.push(Item {
                transform: Transform::new([120.0, 8.0], [72.0, 40.0]),
                locked: false,
                kind: ItemKind::Rect {
                    ink: ink(tokens::TEXT_SECONDARY),
                    width: 2.0,
                },
            });
        });
    }
    let scene = rig.app.export_scene(1.0).expect("the board plans");
    let mut checker = RgbaImage::new(8, 6);
    for (x, y, pixel) in checker.enumerate_pixels_mut() {
        *pixel = if (x + y) % 2 == 0 {
            Rgba([220, 90, 60, 255])
        } else {
            Rgba([60, 90, 220, 255])
        };
    }
    (scene, vec![Some(checker)])
}

/// Values worked out by hand from the scene, so a golden rewritten from a
/// broken renderer still fails. The bounds start at board point (7, 7): the
/// line reaches x 7 and the rectangle's stroke y 7. The arrow head is 10
/// long, so the arrow reaches x 195; the line reaches y 133.
#[test]
fn the_golden_scene_has_hand_computed_pixels() {
    let (scene, images) = golden_scene();
    let image = compose_images(&scene, &images, &text_context());
    assert_eq!(image.dimensions(), (188, 126));

    // Board (150, 120) has no item: the bare board colour.
    assert_eq!(image.get_pixel(143, 113).0, [0x16, 0x15, 0x1a, 255]);

    // Board (90, 100) is inside the note, clear of its text and corners: the
    // amber ink at alpha 40 over the board, (58, 49, 40).
    let sticky = image.get_pixel(83, 93).0;
    for (got, want) in sticky.iter().zip([58u8, 49, 40, 255]) {
        assert!(got.abs_diff(want) <= 1, "sticky pixel {sticky:?}");
    }

    // The 8 by 6 checker fills board (8, 8) to (56, 40), 6 points a column:
    // the first column is coral, the second blue.
    let coral = image.get_pixel(3, 3).0;
    assert!(coral[0] > coral[2], "first column {coral:?}");
    let blue = image.get_pixel(9, 3).0;
    assert!(blue[2] > blue[0], "second column {blue:?}");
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
            let index = u32::try_from(index).expect("a pixel index fits u32");
            let x = index / 4 % image.width();
            let y = index / 4 / image.width();
            (x, y, index % 4, *got, *want)
        })
        .collect();
    assert!(
        differing.is_empty(),
        "the export differs from the golden at {differing:?} (x, y, channel, got, want); \
         rewrite it with write_the_golden"
    );
}
