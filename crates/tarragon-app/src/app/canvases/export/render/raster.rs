//! The raster primitives of an export: pixel ranges, lines, rounded boxes,
//! and the premultiplied blend every paint ends in.

use eframe::egui::{Color32, Pos2, Rect, pos2, vec2};
use image::RgbaImage;

use super::Scene;

/// The pixel box of a scene rect.
pub(super) fn pixel_rect(scene: &Scene, rect: Rect) -> Rect {
    Rect::from_min_max(scene.to_pixels(rect.min), scene.to_pixels(rect.max))
}

/// The clamped pixel index range of a coordinate range, also clamped to the
/// clip range.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "pixel indices from clamped coordinates"
)]
pub(super) fn pixel_range(
    min: f32,
    max: f32,
    size: u32,
    clip_min: f32,
    clip_max: f32,
) -> (u32, u32) {
    let low = min.max(clip_min).max(0.0);
    let high = max
        .min(clip_max)
        .min(size.saturating_sub(1) as f32)
        .max(low);
    (low as u32, high as u32)
}

/// Blend one premultiplied colour over a pixel.
pub(super) fn blend(image: &mut RgbaImage, x: u32, y: u32, color: Color32, coverage: f32) {
    let weights = [
        f32::from(color.r()) / 255.0 * coverage,
        f32::from(color.g()) / 255.0 * coverage,
        f32::from(color.b()) / 255.0 * coverage,
        f32::from(color.a()) / 255.0 * coverage,
    ];
    blend_pixel(image, x, y, weights);
}

/// Blend one premultiplied `[r, g, b, a]` colour over a pixel.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "channel values clamped to bytes"
)]
pub(super) fn blend_pixel(image: &mut RgbaImage, x: u32, y: u32, src: [f32; 4]) {
    if x >= image.width() || y >= image.height() {
        return;
    }
    let inverse = 1.0 - src[3].clamp(0.0, 1.0);
    let pixel = image.get_pixel_mut(x, y);
    for (dst, source) in pixel.0.iter_mut().zip(src) {
        let value = source + f32::from(*dst) / 255.0 * inverse;
        *dst = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}

/// Paint one line segment with a feathered edge, in premultiplied colour.
#[expect(clippy::cast_precision_loss, reason = "pixel indices as centres")]
pub(super) fn draw_segment(image: &mut RgbaImage, from: Pos2, to: Pos2, width: f32, ink: Color32) {
    if width <= 0.0 {
        return;
    }
    let radius = width / 2.0;
    let fade = width.min(1.0);
    let boxed = Rect::from_two_pos(from, to).expand(radius + 1.0);
    let (x0, x1) = pixel_range(
        boxed.min.x,
        boxed.max.x,
        image.width(),
        boxed.min.x,
        boxed.max.x,
    );
    let (y0, y1) = pixel_range(
        boxed.min.y,
        boxed.max.y,
        image.height(),
        boxed.min.y,
        boxed.max.y,
    );
    let along = to - from;
    let length = along.length_sq();
    for y in y0..=y1 {
        for x in x0..=x1 {
            let point = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let t = if length <= f32::EPSILON {
                0.0
            } else {
                ((point - from).dot(along) / length).clamp(0.0, 1.0)
            };
            let distance = (from + along * t - point).length();
            let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0) * fade;
            if coverage > 0.0 {
                blend(image, x, y, ink, coverage);
            }
        }
    }
}

/// Fill a rounded rectangle with a premultiplied colour.
#[expect(clippy::cast_precision_loss, reason = "pixel indices as centres")]
pub(in crate::app) fn fill_round_rect(
    image: &mut RgbaImage,
    rect: Rect,
    radius: f32,
    color: Color32,
) {
    let (x0, x1) = pixel_range(
        rect.min.x,
        rect.max.x,
        image.width(),
        rect.min.x,
        rect.max.x,
    );
    let (y0, y1) = pixel_range(
        rect.min.y,
        rect.max.y,
        image.height(),
        rect.min.y,
        rect.max.y,
    );
    let radius = radius.min(rect.width().min(rect.height()) / 2.0);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let distance = round_rect_distance(pos2(x as f32 + 0.5, y as f32 + 0.5), rect, radius);
            let coverage = (0.5 - distance).clamp(0.0, 1.0);
            if coverage > 0.0 {
                blend(image, x, y, color, coverage);
            }
        }
    }
}

/// Stroke a rounded rectangle outline, centred on its edge.
#[expect(clippy::cast_precision_loss, reason = "pixel indices as centres")]
pub(super) fn stroke_round_rect(
    image: &mut RgbaImage,
    rect: Rect,
    radius: f32,
    color: Color32,
    width: f32,
) {
    let boxed = rect.expand(width / 2.0 + 1.0);
    let (x0, x1) = pixel_range(
        boxed.min.x,
        boxed.max.x,
        image.width(),
        boxed.min.x,
        boxed.max.x,
    );
    let (y0, y1) = pixel_range(
        boxed.min.y,
        boxed.max.y,
        image.height(),
        boxed.min.y,
        boxed.max.y,
    );
    let radius = radius.min(rect.width().min(rect.height()) / 2.0);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let distance = round_rect_distance(pos2(x as f32 + 0.5, y as f32 + 0.5), rect, radius);
            let coverage = (width / 2.0 + 0.5 - distance.abs()).clamp(0.0, 1.0);
            if coverage > 0.0 {
                blend(image, x, y, color, coverage);
            }
        }
    }
}

/// The signed distance from `point` to a rounded rectangle edge.
fn round_rect_distance(point: Pos2, rect: Rect, radius: f32) -> f32 {
    let center = rect.center();
    let half = rect.size() / 2.0;
    let corner = vec2(
        (point.x - center.x).abs() - half.x + radius,
        (point.y - center.y).abs() - half.y + radius,
    );
    let outside = vec2(corner.x.max(0.0), corner.y.max(0.0)).length();
    outside + corner.x.max(corner.y).min(0.0) - radius
}
