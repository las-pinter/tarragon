//! The text pass of an export: lay out the items at the export scale and
//! paint their glyphs from the egui font atlas, so the export matches the
//! board's text.

use std::sync::Arc;

use eframe::egui::{self, Color32, Context, FontId, Pos2, Rect, pos2, vec2};
use image::RgbaImage;
use tarragon_ui::canvas::{STICKY_PAD, STICKY_POINTS, label_wrap};

use super::raster::{blend, pixel_range, pixel_rect};
use super::{Scene, SceneItem};

/// One laid-out text block, ready to paint.
pub(super) struct TextDraw {
    /// The laid-out text.
    galley: Arc<egui::Galley>,
    /// The top-left corner in image pixels.
    origin: Pos2,
    /// The box the text may not leave, in image pixels.
    clip: Option<Rect>,
}

/// Lay out one item's text, if it holds any.
pub(super) fn prepare(scene: &Scene, item: &SceneItem, ctx: &Context) -> Option<TextDraw> {
    match item {
        SceneItem::Text {
            rect,
            text,
            points,
            ink,
        } => {
            let font = FontId::proportional(points * scene.scale);
            // A label wraps at its frame, as the board paints it.
            let wrap = label_wrap(rect.width()) * scene.scale;
            let galley = ctx.fonts_mut(|fonts| fonts.layout(text.clone(), font, *ink, wrap));
            Some(TextDraw {
                galley,
                origin: scene.to_pixels(rect.min),
                clip: None,
            })
        }
        SceneItem::Sticky { rect, text, ink } => {
            let wrap = ((rect.width() - 2.0 * STICKY_PAD) * scene.scale).max(1.0);
            let font = FontId::proportional(STICKY_POINTS * scene.scale);
            let galley = ctx.fonts_mut(|fonts| fonts.layout(text.clone(), font, *ink, wrap));
            Some(TextDraw {
                galley,
                origin: scene.to_pixels(rect.min + vec2(STICKY_PAD, STICKY_PAD)),
                clip: Some(pixel_rect(scene, *rect)),
            })
        }
        _ => None,
    }
}

/// Paint `galley` with its top-left corner at `origin`, one point of the
/// layout to one pixel.
pub(in crate::app) fn paint_galley(
    image: &mut RgbaImage,
    galley: Arc<egui::Galley>,
    origin: Pos2,
    ctx: &Context,
) {
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "the method itself does not fit the lifetimes"
    )]
    let atlas = ctx.fonts(|fonts| fonts.image());
    let text = TextDraw {
        galley,
        origin,
        clip: None,
    };
    paint(image, &text, &atlas);
}

/// Paint one laid-out text block from the font atlas.
pub(super) fn paint(image: &mut RgbaImage, text: &TextDraw, atlas: &egui::ColorImage) {
    for placed in &text.galley.rows {
        let mesh = &placed.row.visuals.mesh;
        let row_origin = text.origin + placed.pos.to_vec2();
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let corners = triangle.map(|index| {
                let vertex = &mesh.vertices[index as usize];
                (row_origin + vertex.pos.to_vec2(), vertex.uv, vertex.color)
            });
            paint_triangle(image, &corners, atlas, text.clip);
        }
    }
}

/// Paint one triangle of text, sampling the atlas by its texel UVs.
#[expect(clippy::cast_precision_loss, reason = "pixel indices as centres")]
fn paint_triangle(
    image: &mut RgbaImage,
    triangle: &[(Pos2, Pos2, Color32)],
    atlas: &egui::ColorImage,
    clip: Option<Rect>,
) {
    let (a, uv_a, color_a) = triangle[0];
    let (b, uv_b, color_b) = triangle[1];
    let (c, uv_c, color_c) = triangle[2];
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() <= f32::EPSILON {
        return;
    }
    let boxed = Rect::from_points(&[a, b, c]);
    let clip = clip.unwrap_or(Rect::EVERYTHING);
    let (x0, x1) = pixel_range(
        boxed.min.x,
        boxed.max.x,
        image.width(),
        clip.min.x,
        clip.max.x,
    );
    let (y0, y1) = pixel_range(
        boxed.min.y,
        boxed.max.y,
        image.height(),
        clip.min.y,
        clip.max.y,
    );
    for y in y0..=y1 {
        for x in x0..=x1 {
            let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((b.x - p.x) * (c.y - p.y) - (b.y - p.y) * (c.x - p.x)) / area;
            let w1 = ((c.x - p.x) * (a.y - p.y) - (c.y - p.y) * (a.x - p.x)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                continue;
            }
            let uv = pos2(
                uv_a.x * w0 + uv_b.x * w1 + uv_c.x * w2,
                uv_a.y * w0 + uv_b.y * w1 + uv_c.y * w2,
            );
            let color = mix_color(color_a, color_b, color_c, [w0, w1, w2]);
            let coverage = atlas_coverage(atlas, uv);
            if coverage > 0.0 {
                blend(image, x, y, color, coverage);
            }
        }
    }
}

/// The coverage the atlas holds at a texel UV.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "atlas texel indices"
)]
fn atlas_coverage(atlas: &egui::ColorImage, uv: Pos2) -> f32 {
    let x = uv.x.floor();
    let y = uv.y.floor();
    if x < 0.0 || y < 0.0 {
        return 0.0;
    }
    let x = x as usize;
    let y = y as usize;
    if x >= atlas.size[0] || y >= atlas.size[1] {
        return 0.0;
    }
    let pixel = atlas.pixels[y * atlas.size[0] + x];
    f32::from(pixel.a()) / 255.0
}

/// Blend a premultiplied colour weighted by the three barycentric weights.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "channel values clamped to bytes"
)]
fn mix_color(a: Color32, b: Color32, c: Color32, weights: [f32; 3]) -> Color32 {
    let channel = |a: u8, b: u8, c: u8| {
        (f32::from(a) * weights[0] + f32::from(b) * weights[1] + f32::from(c) * weights[2])
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_premultiplied(
        channel(a.r(), b.r(), c.r()),
        channel(a.g(), b.g(), c.g()),
        channel(a.b(), b.b(), c.b()),
        channel(a.a(), b.a(), c.a()),
    )
}
