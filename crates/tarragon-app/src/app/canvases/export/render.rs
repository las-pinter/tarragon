//! The pixel work of an export: decode the images, compose the board, and
//! write the PNG.
//!
//! Blending is premultiplied sRGB, as egui's renderer blends, so the export
//! matches the board's colours.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::path::{Path, PathBuf};

use eframe::egui::{Color32, Context, Pos2, Rect, pos2, vec2};
use image::{Rgba, RgbaImage};
use tarragon_ui::canvas::{ARROW_HEAD_TURN, STICKY_RADIUS, STICKY_TINT_ALPHA};
use tarragon_ui::tokens;

use super::{BACKGROUND, Scene, SceneImage, SceneItem, scene_point};

mod save;
mod text;

pub(super) use save::save;

/// Compose `scene` and write it at `destination`; the answer is the written
/// path.
pub(super) fn export(scene: &Scene, ctx: &Context, destination: &Path) -> Result<PathBuf, String> {
    let sources: Vec<Option<PathBuf>> = scene
        .items
        .iter()
        .filter_map(|item| match item {
            SceneItem::Image(image) => Some(image.source.clone()),
            _ => None,
        })
        .collect();
    // Decode each image just before it paints, so only one file's pixels are
    // held past its item.
    let image = compose(scene, ctx, |index| {
        sources
            .get(index)
            .and_then(Option::as_ref)
            .and_then(|path| decode(path))
    });
    save(&image, destination)?;
    Ok(destination.to_path_buf())
}

/// Decode one file through the render crate, which applies the orientation
/// and the decode limits and covers formats the image crate does not, such as
/// PSD.
fn decode(path: &Path) -> Option<RgbaImage> {
    tarragon_render::registry::render(path)
        .ok()
        .map(|image| image.to_rgba8())
}

/// Compose the scene over the board colour. `image` decodes the nth image
/// item on demand.
pub(super) fn compose(
    scene: &Scene,
    ctx: &Context,
    mut pixels: impl FnMut(usize) -> Option<RgbaImage>,
) -> RgbaImage {
    let (width, height) = scene.pixel_size();
    let mut image = RgbaImage::from_pixel(width, height, Rgba(BACKGROUND.to_array()));
    // Lay out every text first, so the atlas holds all its glyphs before the
    // paint pass samples it.
    let texts: Vec<_> = scene
        .items
        .iter()
        .map(|item| text::prepare(scene, item, ctx))
        .collect();
    #[allow(clippy::redundant_closure_for_method_calls)]
    let atlas = ctx.fonts(|fonts| fonts.image());
    let mut image_index = 0;
    for (index, item) in scene.items.iter().enumerate() {
        match item {
            SceneItem::Image(image_item) => {
                let decoded = pixels(image_index);
                image_index += 1;
                draw_image(&mut image, scene, image_item, decoded.as_ref());
            }
            SceneItem::Text { .. } => {
                if let Some(text) = &texts[index] {
                    text::paint(&mut image, text, &atlas);
                }
            }
            SceneItem::Sticky { rect, ink, .. } => {
                fill_sticky(&mut image, scene, *rect, *ink);
                if let Some(text) = &texts[index] {
                    text::paint(&mut image, text, &atlas);
                }
            }
            SceneItem::Stroke { ink, width, points } => {
                draw_stroke(&mut image, scene, *ink, *width, points);
            }
            SceneItem::Arrow {
                ink,
                width,
                from,
                to,
            } => draw_arrow(&mut image, scene, *ink, *width, *from, *to),
            SceneItem::Line {
                ink,
                width,
                from,
                to,
            } => {
                let segment = [
                    scene.to_pixels(scene_point(*from)),
                    scene.to_pixels(scene_point(*to)),
                ];
                draw_segment(
                    &mut image,
                    segment[0],
                    segment[1],
                    width * scene.scale,
                    *ink,
                );
            }
            SceneItem::Rect { ink, width, rect } => {
                draw_rect(&mut image, scene, *rect, width * scene.scale, *ink);
            }
        }
    }
    image
}

/// Draw one image item, or its placeholder frame when no pixels are read.
fn draw_image(image: &mut RgbaImage, scene: &Scene, item: &SceneImage, pixels: Option<&RgbaImage>) {
    let rect = pixel_rect(scene, item.rect);
    let Some(source) = pixels else {
        draw_placeholder(image, rect, scene.scale);
        return;
    };
    let center = rect.center();
    let (sin, cos) = item.rotation.sin_cos();
    let samples: &[(f32, f32)] = if item.rotation == 0.0 {
        &[(0.0, 0.0)]
    } else {
        &[(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)]
    };
    let boxed = turned_pixels(rect, item.rotation);
    let (x0, x1) = pixel_range(boxed.min.x, boxed.max.x, image.width(), f32::MIN, f32::MAX);
    let (y0, y1) = pixel_range(boxed.min.y, boxed.max.y, image.height(), f32::MIN, f32::MAX);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let pixel = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let mut sum = [0.0_f32; 4];
            let mut weight = 0.0;
            for (dx, dy) in samples {
                let point = pixel + vec2(*dx, *dy);
                let delta = point - center;
                let local = pos2(
                    center.x + delta.x * cos + delta.y * sin,
                    center.y - delta.x * sin + delta.y * cos,
                );
                let u = (local.x - rect.min.x) / rect.width();
                let v = (local.y - rect.min.y) / rect.height();
                let coverage = edge(u, rect.width()) * edge(v, rect.height());
                if coverage <= 0.0 {
                    continue;
                }
                let sample = sample_uv(source, item.uv, u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
                for channel in 0..4 {
                    sum[channel] += sample[channel] * coverage;
                }
                weight += coverage;
            }
            if weight <= 0.0 {
                continue;
            }
            // Every channel is averaged over the samples with the coverage
            // kept in the sum, so a partial edge pixel blends the source over
            // the board as a feathered quad paints it, and RGB never exceeds
            // alpha.
            let total = samples.len() as f32;
            let premultiplied = [
                sum[0] / total,
                sum[1] / total,
                sum[2] / total,
                sum[3] / total,
            ];
            blend_pixel(image, x, y, premultiplied);
        }
    }
}

/// The box a pixel rect occupies when turned about its centre.
fn turned_pixels(rect: Rect, rotation: f32) -> Rect {
    if rotation == 0.0 {
        return rect;
    }
    let center = rect.center();
    let (sin, cos) = rotation.sin_cos();
    let turned = |point: Pos2| {
        let delta = point - center;
        pos2(
            center.x + delta.x * cos - delta.y * sin,
            center.y + delta.x * sin + delta.y * cos,
        )
    };
    Rect::from_points(&[
        turned(rect.left_top()),
        turned(rect.right_top()),
        turned(rect.right_bottom()),
        turned(rect.left_bottom()),
    ])
}

/// How much of a pixel lies inside a fractional coordinate, in pixels.
fn edge(fraction: f32, size: f32) -> f32 {
    (fraction.min(1.0 - fraction) * size + 0.5).clamp(0.0, 1.0)
}

/// Sample the source at `u`/`v` fractions of the crop window, in premultiplied
/// RGBA.
fn sample_uv(source: &RgbaImage, uv: Rect, u: f32, v: f32) -> [f32; 4] {
    let width = source.width() as f32;
    let height = source.height() as f32;
    let fx = uv.min.x + u * (uv.max.x - uv.min.x);
    let fy = uv.min.y + v * (uv.max.y - uv.min.y);
    let x = fx * width - 0.5;
    let y = fy * height - 0.5;
    let x0 = x.floor();
    let y0 = y.floor();
    let tx = x - x0;
    let ty = y - y0;
    let pixel = |x: f32, y: f32| {
        let x = (x as i64).clamp(0, i64::from(source.width()) - 1);
        let y = (y as i64).clamp(0, i64::from(source.height()) - 1);
        let pixel = source.get_pixel(x as u32, y as u32).0;
        let alpha = f32::from(pixel[3]) / 255.0;
        [
            f32::from(pixel[0]) / 255.0 * alpha,
            f32::from(pixel[1]) / 255.0 * alpha,
            f32::from(pixel[2]) / 255.0 * alpha,
            alpha,
        ]
    };
    let top = pixel(x0, y0);
    let top_right = pixel(x0 + 1.0, y0);
    let bottom = pixel(x0, y0 + 1.0);
    let bottom_right = pixel(x0 + 1.0, y0 + 1.0);
    let mut out = [0.0; 4];
    for channel in 0..4 {
        let upper = top[channel] + (top_right[channel] - top[channel]) * tx;
        let lower = bottom[channel] + (bottom_right[channel] - bottom[channel]) * tx;
        out[channel] = upper + (lower - upper) * ty;
    }
    out
}

/// Paint the grey frame of an image with no readable pixels: the board's
/// placeholder without its label or button.
fn draw_placeholder(image: &mut RgbaImage, rect: Rect, scale: f32) {
    let radius = f32::from(tokens::RADIUS_M) * scale;
    fill_round_rect(image, rect, radius, tokens::BG_TERTIARY, 1.0);
    stroke_round_rect(image, rect, radius, tokens::BORDER_SUBTLE, scale.max(1.0));
}

/// Fill one sticky note's tinted box.
fn fill_sticky(image: &mut RgbaImage, scene: &Scene, rect: Rect, ink: Color32) {
    let radius = f32::from(STICKY_RADIUS) * scene.scale;
    let tint = Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), STICKY_TINT_ALPHA);
    fill_round_rect(image, pixel_rect(scene, rect), radius, tint, 1.0);
}

/// Paint every segment of a pen stroke.
fn draw_stroke(
    image: &mut RgbaImage,
    scene: &Scene,
    ink: Color32,
    width: f32,
    points: &[[f32; 2]],
) {
    let points: Vec<Pos2> = points
        .iter()
        .map(|point| scene.to_pixels(scene_point(*point)))
        .collect();
    let width = width * scene.scale;
    match points.as_slice() {
        [] => {}
        [one] => draw_segment(image, *one, *one, width, ink),
        _ => {
            for pair in points.windows(2) {
                draw_segment(image, pair[0], pair[1], width, ink);
            }
        }
    }
}

/// Paint an arrow: its shaft and a two-line head.
fn draw_arrow(
    image: &mut RgbaImage,
    scene: &Scene,
    ink: Color32,
    width: f32,
    from: [f32; 2],
    to: [f32; 2],
) {
    let tail = scene.to_pixels(scene_point(from));
    let head = scene.to_pixels(scene_point(to));
    let reach = tarragon_ui::canvas::head_length(width) * scene.scale;
    let width = width * scene.scale;
    draw_segment(image, tail, head, width, ink);
    let direction = head - tail;
    if direction.length() <= f32::EPSILON {
        return;
    }
    let direction = direction.normalized();
    let turn = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        vec2(
            direction.x * cos - direction.y * sin,
            direction.x * sin + direction.y * cos,
        )
    };
    let left = head - turn(ARROW_HEAD_TURN) * reach;
    let right = head - turn(-ARROW_HEAD_TURN) * reach;
    draw_segment(image, head, left, width, ink);
    draw_segment(image, head, right, width, ink);
}

/// Paint the four edges of a rectangle outline.
fn draw_rect(image: &mut RgbaImage, scene: &Scene, rect: Rect, width: f32, ink: Color32) {
    let rect = pixel_rect(scene, rect);
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    for index in 0..4 {
        draw_segment(image, corners[index], corners[(index + 1) % 4], width, ink);
    }
}

/// Paint one line segment with a feathered edge, in premultiplied colour.
fn draw_segment(image: &mut RgbaImage, from: Pos2, to: Pos2, width: f32, ink: Color32) {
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
fn fill_round_rect(image: &mut RgbaImage, rect: Rect, radius: f32, color: Color32, alpha: f32) {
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
            let coverage = (0.5 - distance).clamp(0.0, 1.0) * alpha;
            if coverage > 0.0 {
                blend(image, x, y, color, coverage);
            }
        }
    }
}

/// Stroke a rounded rectangle outline, centred on its edge.
fn stroke_round_rect(image: &mut RgbaImage, rect: Rect, radius: f32, color: Color32, width: f32) {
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

/// The pixel box of a scene rect.
pub(super) fn pixel_rect(scene: &Scene, rect: Rect) -> Rect {
    Rect::from_min_max(scene.to_pixels(rect.min), scene.to_pixels(rect.max))
}

/// The clamped pixel index range of a coordinate range, also clamped to the
/// clip range.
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
fn blend_pixel(image: &mut RgbaImage, x: u32, y: u32, src: [f32; 4]) {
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
