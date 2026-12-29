//! The picture that follows the pointer while files are dragged out.

use std::path::Path;

use eframe::egui::{Context, FontId, Rect, pos2, vec2};
use image::imageops::{FilterType, overlay, resize};
use image::{Rgba, RgbaImage};
use tarragon_drag::{DragError, DragImage};
use tarragon_ui::preview::budget::scaled_size;
use tarragon_ui::tokens;

use crate::app::canvases::export::render::{fill_round_rect, paint_galley};
use crate::thumbs::color_image;

/// The longest side of the thumbnail in points.
const EDGE: f32 = 96.0;

/// From the pointer to the picture in points, so that the pointer does not
/// hide it.
const OFFSET: (i32, i32) = (12, 12);

/// The picture for a drag of `count` files: the thumbnail in the cache file
/// `tier`, and the count when there is more than one file. A plain square
/// stands in for a thumbnail that is not there.
pub(super) fn picture(
    ctx: &Context,
    tier: Option<&Path>,
    count: usize,
) -> Result<DragImage, DragError> {
    let scale = ctx.pixels_per_point();
    let mut image = thumbnail(tier, pixels(EDGE * scale));
    if count > 1 {
        image = with_count(image, ctx, count, scale);
    }
    let (width, height) = image.dimensions();
    DragImage::new(width, height, scale, OFFSET, image.into_raw())
}

/// The thumbnail at most `edge` pixels long, with premultiplied alpha.
fn thumbnail(tier: Option<&Path>, edge: u32) -> RgbaImage {
    let decoded = tier.and_then(|tier| {
        image::open(tier)
            .inspect_err(|error| tracing::warn!("cannot decode {}: {error}", tier.display()))
            .ok()
    });
    let Some(decoded) = decoded else {
        return RgbaImage::from_pixel(edge, edge, Rgba(tokens::BG_TERTIARY.to_array()));
    };
    let mut image = decoded.to_rgba8();
    // Premultiplied first, so that clear pixels do not tint the edges.
    let premultiplied = color_image(&image).pixels;
    for (pixel, color) in image.pixels_mut().zip(premultiplied) {
        pixel.0 = color.to_array();
    }
    let (width, height) = scaled_size(image.dimensions(), edge);
    if (width, height) == image.dimensions() {
        return image;
    }
    resize(&image, width, height, FilterType::Triangle)
}

/// `image` with `count` in its top right corner. A picture that is too small
/// for the count grows.
fn with_count(image: RgbaImage, ctx: &Context, count: usize, scale: f32) -> RgbaImage {
    let font = FontId::proportional(tokens::SIZE_CAPTION * scale);
    let galley =
        ctx.fonts_mut(|fonts| fonts.layout_no_wrap(count.to_string(), font, tokens::CORAL_DARK));
    let text = galley.size();
    let height = text.y + tokens::SPACING_XS * scale;
    let badge = vec2(
        (text.x + 2.0 * tokens::SPACING_XS * scale).max(height),
        height,
    );
    let mut image = grown(image, pixels(badge.x), pixels(badge.y));
    #[expect(clippy::cast_precision_loss, reason = "a small picture")]
    let right = image.width() as f32;
    let rect = Rect::from_min_max(pos2(right - badge.x, 0.0), pos2(right, badge.y));
    fill_round_rect(&mut image, rect, badge.y / 2.0, tokens::CORAL_STRONG);
    paint_galley(&mut image, galley, rect.center() - text / 2.0, ctx);
    image
}

/// `image` on a clear ground of at least `width` by `height` pixels.
fn grown(image: RgbaImage, width: u32, height: u32) -> RgbaImage {
    if image.width() >= width && image.height() >= height {
        return image;
    }
    let mut ground = RgbaImage::new(image.width().max(width), image.height().max(height));
    overlay(&mut ground, &image, 0, 0);
    ground
}

/// A length in whole pixels, at least one.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a small positive length"
)]
fn pixels(length: f32) -> u32 {
    length.ceil().max(1.0) as u32
}

#[cfg(test)]
mod tests;
