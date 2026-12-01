//! Tests for the PNG export: the plan, the composition, and the golden image.
//!
//! This module holds the shared fixtures; the tests live in the child modules
//! with the part they cover.

use std::time::Duration;

use eframe::egui::{Context, Rect};
use image::{Rgba, RgbaImage};

use super::render::compose;
use super::{Scene, SceneImage, SceneItem, scene_bounds};

mod golden;
mod paint;
mod plan;

/// How long a test waits for the export thread.
pub(super) const WAIT: Duration = Duration::from_secs(20);

/// A context with the app's fonts, as the board lays text out.
pub(super) fn text_context() -> Context {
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
pub(super) fn compose_images(
    scene: &Scene,
    images: &[Option<RgbaImage>],
    ctx: &Context,
) -> RgbaImage {
    compose(scene, ctx, |index| images.get(index).and_then(Clone::clone))
}

/// A scene of one image at `rect`, with `pixels` as its source.
pub(super) fn image_scene(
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
pub(super) fn four_colours() -> RgbaImage {
    let mut image = RgbaImage::new(2, 2);
    image.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    image.put_pixel(1, 0, Rgba([0, 255, 0, 255]));
    image.put_pixel(0, 1, Rgba([0, 0, 255, 255]));
    image.put_pixel(1, 1, Rgba([255, 255, 255, 255]));
    image
}

/// A 4x4 source: each 2x2 quadrant one colour, so a crop into the middle
/// samples the inner corner of every quadrant.
pub(super) fn quadrants() -> RgbaImage {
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
pub(super) fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
    image.get_pixel(x, y).0
}
