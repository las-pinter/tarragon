//! The plan tests: which items, which bounds, which files, and which pixels.

use std::time::{Duration, Instant};

use eframe::egui::{Rect, pos2, vec2};
use image::{Rgba, RgbaImage};

use super::{WAIT, text_context};
use crate::app::canvases::export::{SceneItem, Stop};
use crate::app::preview_tests::Rig;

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
    assert_eq!(rig.app.export_scene(1.0).map(|_| ()), Err(Stop::Empty));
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
fn the_plan_reads_the_tier_the_scale_needs() {
    use tarragon_cache::store::CacheStore;
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};
    use tarragon_core::tier::Tier;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let source = rig.dir.0.join("shot.png");
    RgbaImage::from_pixel(2, 2, Rgba([10, 20, 30, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source");
    let uuid = "plan-uuid";
    let key = tarragon_core::path_key::path_key(&rig.dir.0);
    rig.app
        .db
        .upsert_folder_uuid(&key, uuid)
        .expect("store the folder id");
    let folder = rig.dir.0.file_name().expect("a folder name");
    let folder = folder.to_string_lossy().into_owned();
    let cache = CacheStore::new(rig.app.cache_root.clone());
    let stored =
        image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(64, 48, Rgba([9, 9, 9, 255])));
    let entry = cache
        .write_all(&stored, &folder, uuid, "shot.png")
        .expect("write the tiers");
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            // 400 scene points at 1× need the 1024 tier.
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [400.0, 400.0]),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: source.to_string_lossy().into_owned(),
                    },
                },
            });
        });
    }
    let scene = rig.app.export_scene(1.0).expect("the board plans");
    let SceneItem::Image(image) = &scene.items[0] else {
        panic!("an image item");
    };
    assert_eq!(image.source.as_deref(), Some(entry.path(Tier::Preview1024)));

    // Without the wanted tier the plan takes the sharper one that remains.
    std::fs::remove_file(entry.path(Tier::Preview1024)).expect("drop the 1024 file");
    let scene = rig.app.export_scene(1.0).expect("the board plans");
    let SceneItem::Image(image) = &scene.items[0] else {
        panic!("an image item");
    };
    assert_eq!(image.source.as_deref(), Some(entry.path(Tier::Full)));

    // With only smaller tiers left, the sharpest of those serves the export.
    std::fs::remove_file(entry.path(Tier::Full)).expect("drop the full file");
    let scene = rig.app.export_scene(1.0).expect("the board plans");
    let SceneItem::Image(image) = &scene.items[0] else {
        panic!("an image item");
    };
    assert_eq!(image.source.as_deref(), Some(entry.path(Tier::Thumb320)));
}

#[test]
fn without_a_folder_id_the_plan_uses_the_source_file() {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let source = rig.dir.0.join("bare.png");
    RgbaImage::from_pixel(2, 2, Rgba([10, 20, 30, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source");
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [100.0, 100.0]),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: source.to_string_lossy().into_owned(),
                    },
                },
            });
        });
    }
    let scene = rig.app.export_scene(1.0).expect("the board plans");
    let SceneItem::Image(image) = &scene.items[0] else {
        panic!("an image item");
    };
    assert_eq!(image.source.as_deref(), Some(source.as_path()));
}

#[test]
fn the_plan_pins_crop_flip_rotation_ink_and_font() {
    use tarragon_canvas::{Crop, ImageSource, Ink, Item, ItemKind, TextSize, Transform};
    use tarragon_ui::tokens;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let source = rig.dir.0.join("mapped.png");
    RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source");
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            let mut transform = Transform::new([30.0, 40.0], [200.0, 100.0]);
            transform.rotation = 0.5;
            transform.flip_h = true;
            transform.crop = Some(Crop {
                x: 0.25,
                y: 0.5,
                width: 0.5,
                height: 0.25,
            });
            canvas.items.push(Item {
                transform,
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: source.to_string_lossy().into_owned(),
                    },
                },
            });
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [10.0, 10.0]),
                locked: false,
                kind: ItemKind::Text {
                    text: "Pin".to_owned(),
                    size: TextSize::L,
                    ink: Ink {
                        rgba: tokens::CORAL_BRIGHT.to_array(),
                    },
                },
            });
        });
    }
    let scene = rig.app.export_scene(1.0).expect("the board plans");
    let SceneItem::Image(image) = &scene.items[0] else {
        panic!("an image item");
    };
    assert_eq!(
        image.rect,
        Rect::from_min_size(pos2(30.0, 40.0), vec2(200.0, 100.0))
    );
    assert_eq!(image.rotation, 0.5);
    // The crop window with the horizontal flip runs back from its right edge.
    assert_eq!(
        image.uv,
        Rect::from_min_max(pos2(0.75, 0.5), pos2(0.25, 0.75))
    );
    let SceneItem::Text { points, ink, .. } = &scene.items[1] else {
        panic!("a text item");
    };
    assert_eq!(*points, 36.0, "the L preset reaches the plan");
    assert_eq!(*ink, tokens::CORAL_BRIGHT, "the ink reaches the plan");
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
    rig.app.canvas_export_pending = Some(crate::app::canvases::export::Pending {
        scene,
        edge_cap: 8192,
    });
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
    assert_eq!(
        written.color(),
        image::ColorType::Rgb8,
        "the file has no alpha"
    );
}

#[test]
fn the_export_name_replaces_the_canvas_extension() {
    assert_eq!(
        crate::app::canvases::export::export_name(std::path::Path::new(
            "/canvases/Forest spirits.tcanvas"
        )),
        "Forest spirits.png"
    );
    assert_eq!(
        crate::app::canvases::export::export_name(std::path::Path::new(
            "/canvases/Board.v2.tcanvas"
        )),
        "Board.v2.png"
    );
}
