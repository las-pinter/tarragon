//! Tests for canvas jobs built from an absolute path.

use std::collections::HashSet;

use image::{Rgba, RgbaImage};
use tarragon_core::tier::Tier;

use super::*;

#[test]
fn a_canvas_request_renders_a_path_outside_the_open_folder() {
    let dir = TempDir::new();
    let loose = dir.sub("loose");
    let file = loose.join("ref.png");
    write_png(&file, 255);
    let mut setup = start(dir, 1, Arc::new(tarragon_render::registry::render));

    let generation = setup.results.generation();
    assert!(
        setup
            .pipeline
            .request_canvas(file.clone(), Tier::Preview1024)
    );
    let result = setup.results.recv_timeout(WAIT).expect("the canvas result");
    assert_eq!(result.key, file);
    assert_eq!(result.generation, generation);
    assert_eq!(result.tier, Tier::Preview1024);
    assert!(result.outcome.is_ok());
    assert!(result.tier_image.is_some());
}

#[test]
fn a_canvas_request_for_a_missing_file_is_refused() {
    let dir = TempDir::new();
    let mut setup = start(dir, 1, Arc::new(tarragon_render::registry::render));
    let gone = setup.dir.0.join("gone.png");
    assert!(!setup.pipeline.request_canvas(gone, Tier::Thumb320));
}

#[test]
fn a_second_canvas_request_serves_the_tier_from_the_cache() {
    let dir = TempDir::new();
    let loose = dir.sub("loose");
    let file = loose.join("ref.png");
    write_png(&file, 255);
    let mut setup = start(dir, 1, Arc::new(tarragon_render::registry::render));

    assert!(
        setup
            .pipeline
            .request_canvas(file.clone(), Tier::Preview1024)
    );
    let first = setup.results.recv_timeout(WAIT).expect("the first result");
    assert!(first.dimensions.is_some(), "a fresh render");
    setup.pipeline.flush();

    assert!(setup.pipeline.request_canvas(file, Tier::Preview1024));
    let second = setup.results.recv_timeout(WAIT).expect("the second result");
    assert!(second.dimensions.is_none(), "a cache hit");
    assert_eq!(second.tier, Tier::Preview1024);
    assert!(second.tier_image.is_some());
}

#[test]
fn a_cache_without_the_wanted_tier_renders_again() {
    let dir = TempDir::new();
    let loose = dir.sub("loose");
    let file = loose.join("ref.png");
    write_png(&file, 255);
    let mut setup = start(dir, 1, Arc::new(tarragon_render::registry::render));

    assert!(
        setup
            .pipeline
            .request_canvas(file.clone(), Tier::Preview1024)
    );
    setup.results.recv_timeout(WAIT).expect("the first result");
    setup.pipeline.flush();
    std::fs::remove_dir_all(setup.cache_root.join("1024")).expect("remove the tier");

    assert!(setup.pipeline.request_canvas(file, Tier::Preview1024));
    let again = setup.results.recv_timeout(WAIT).expect("the second result");
    assert!(again.dimensions.is_some(), "a fresh render");
    assert!(again.tier_image.is_some());
}

#[test]
fn a_gallery_request_after_a_canvas_request_asks_for_the_320_tier() {
    let dir = TempDir::new();
    let loose = dir.sub("loose");
    let file = loose.join("ref.png");
    write_png(&file, 255);
    let mut setup = start(dir, 1, Arc::new(tarragon_render::registry::render));

    assert!(setup.pipeline.request_canvas(file.clone(), Tier::Full));
    let canvas = setup.results.recv_timeout(WAIT).expect("the canvas result");
    assert_eq!(canvas.tier, Tier::Full);

    let keys = HashSet::from([file]);
    setup.pipeline.request(&keys);
    let gallery = setup
        .results
        .recv_timeout(WAIT)
        .expect("the gallery result");
    assert_eq!(gallery.tier, Tier::Thumb320);
    assert!(gallery.tier_image.is_none());
}

#[test]
fn a_full_canvas_request_carries_the_full_image() {
    let dir = TempDir::new();
    let loose = dir.sub("loose");
    let file = loose.join("large.png");
    let image = RgbaImage::from_fn(400, 300, |x, y| {
        Rgba([
            u8::try_from(x % 256).unwrap_or(0),
            u8::try_from(y % 256).unwrap_or(0),
            90,
            255,
        ])
    });
    image.save(&file).expect("write a png");
    let mut setup = start(dir, 1, Arc::new(tarragon_render::registry::render));

    assert!(setup.pipeline.request_canvas(file, Tier::Full));
    let result = setup.results.recv_timeout(WAIT).expect("the canvas result");
    assert_eq!(result.tier, Tier::Full);
    let full = result.tier_image.expect("the full image");
    assert_eq!(full.dimensions(), (400, 300));
    let thumb = result.outcome.expect("the 320 image");
    assert!(thumb.width().max(thumb.height()) <= 320);
}
