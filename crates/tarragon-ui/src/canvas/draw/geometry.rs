//! The geometry of drawing: spacing, smoothing, bounds, and hit tests.

use egui::vec2;

use super::DrawingKind;

/// The distance between two scene points.
pub(super) fn gap(a: [f32; 2], b: [f32; 2]) -> f32 {
    let delta = vec2(b[0] - a[0], b[1] - a[1]);
    delta.length()
}

/// Smooth a stroke with one Chaikin pass; the ends stay put.
pub(super) fn smooth_stroke(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 2);
    out.push(points[0]);
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        out.push([a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25]);
        out.push([a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75]);
    }
    out.push(points[points.len() - 1]);
    out
}

/// The transform of a stroke: its bounds, at least one point wide.
pub(in crate::canvas) fn points_bounds(points: &[[f32; 2]]) -> ([f32; 2], [f32; 2]) {
    let mut min = points[0];
    let mut max = points[0];
    for point in points {
        min = [min[0].min(point[0]), min[1].min(point[1])];
        max = [max[0].max(point[0]), max[1].max(point[1])];
    }
    (min, [max[0] - min[0], max[1] - min[1]])
}

/// The transform of a two-corner shape: the bounding box.
pub(in crate::canvas) fn corners_bounds(from: [f32; 2], to: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let min = [from[0].min(to[0]), from[1].min(to[1])];
    let max = [from[0].max(to[0]), from[1].max(to[1])];
    (min, [max[0] - min[0], max[1] - min[1]])
}

/// Whether a scene point lies within `tolerance` of a drawing.
pub(in crate::canvas) fn drawing_hit(kind: &DrawingKind, point: [f32; 2], tolerance: f32) -> bool {
    match kind {
        DrawingKind::Stroke { points, .. } => {
            if points.len() == 1 {
                return gap(points[0], point) <= tolerance;
            }
            points
                .windows(2)
                .any(|pair| segment_hit(point, pair[0], pair[1], tolerance))
        }
        DrawingKind::Arrow { from, to, .. } | DrawingKind::Line { from, to, .. } => {
            segment_hit(point, *from, *to, tolerance)
        }
        DrawingKind::Rect { rect, .. } => {
            let min = [rect.min.x, rect.min.y];
            let max = [rect.max.x, rect.max.y];
            let corners = [
                [min[0], min[1]],
                [max[0], min[1]],
                [max[0], max[1]],
                [min[0], max[1]],
            ];
            (0..4).any(|index| {
                segment_hit(point, corners[index], corners[(index + 1) % 4], tolerance)
            })
        }
    }
}

/// Whether a scene point lies within `tolerance` of a segment.
fn segment_hit(point: [f32; 2], from: [f32; 2], to: [f32; 2], tolerance: f32) -> bool {
    let p = vec2(point[0], point[1]);
    let a = vec2(from[0], from[1]);
    let ab = vec2(to[0] - from[0], to[1] - from[1]);
    let length_sq = ab.length_sq();
    let t = if length_sq <= f32::EPSILON {
        0.0
    } else {
        ((p - a).dot(ab) / length_sq).clamp(0.0, 1.0)
    };
    (a + ab * t - p).length() <= tolerance
}
