//! The painting of drawings and of the drag in progress.

use egui::{Color32, CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use super::{CanvasDrawingRow, DrawingDrag, DrawingKind, Tool};

/// The arrow head length as a multiple of the stroke width.
const HEAD_SCALE: f32 = 4.0;
/// The shortest arrow head, in scene points.
const HEAD_MIN: f32 = 10.0;
/// The half-angle of the arrow head, in radians.
const HEAD_TURN: f32 = 0.45;

/// Paint one drawing row inside the scene layer.
pub(in crate::canvas) fn paint_drawing(ui: &Ui, row: &CanvasDrawingRow) {
    match &row.kind {
        DrawingKind::Stroke { ink, width, points } => paint_stroke(ui, points, *ink, *width),
        DrawingKind::Arrow {
            ink,
            width,
            from,
            to,
        } => paint_arrow(ui, *from, *to, *ink, *width),
        DrawingKind::Line {
            ink,
            width,
            from,
            to,
        } => {
            ui.painter().line_segment(
                [pos2(from[0], from[1]), pos2(to[0], to[1])],
                Stroke::new(*width, *ink),
            );
        }
        DrawingKind::Rect { ink, width, rect } => {
            ui.painter().rect_stroke(
                *rect,
                CornerRadius::ZERO,
                Stroke::new(*width, *ink),
                StrokeKind::Middle,
            );
        }
    }
}

/// Paint the drag in progress inside the scene layer.
pub(in crate::canvas) fn paint_drag(
    ui: &Ui,
    tool: Tool,
    drag: &DrawingDrag,
    ink: Color32,
    width: f32,
) {
    match drag {
        DrawingDrag::Stroke(points) => paint_stroke(ui, points, ink, width),
        DrawingDrag::Shape { from, to } => match tool {
            Tool::Arrow => paint_arrow(ui, *from, *to, ink, width),
            Tool::Line => {
                ui.painter().line_segment(
                    [pos2(from[0], from[1]), pos2(to[0], to[1])],
                    Stroke::new(width, ink),
                );
            }
            Tool::Rect => {
                ui.painter().rect_stroke(
                    Rect::from_two_pos(pos2(from[0], from[1]), pos2(to[0], to[1])),
                    CornerRadius::ZERO,
                    Stroke::new(width, ink),
                    StrokeKind::Middle,
                );
            }
            _ => {}
        },
    }
}

/// Paint a pen stroke, or a dot for a single point.
fn paint_stroke(ui: &Ui, points: &[[f32; 2]], ink: Color32, width: f32) {
    let Some(first) = points.first() else {
        return;
    };
    if points.len() == 1 {
        ui.painter()
            .circle_filled(pos2(first[0], first[1]), width / 2.0, ink);
        return;
    }
    let points: Vec<Pos2> = points.iter().map(|p| pos2(p[0], p[1])).collect();
    ui.painter()
        .add(Shape::line(points, Stroke::new(width, ink)));
}

/// Paint an arrow: its shaft and a two-line head.
fn paint_arrow(ui: &Ui, from: [f32; 2], to: [f32; 2], ink: Color32, width: f32) {
    let tail = pos2(from[0], from[1]);
    let head = pos2(to[0], to[1]);
    let stroke = Stroke::new(width, ink);
    ui.painter().line_segment([tail, head], stroke);
    let direction = head - tail;
    if direction.length() <= f32::EPSILON {
        return;
    }
    let head_length = (width * HEAD_SCALE).max(HEAD_MIN);
    let direction = direction.normalized();
    let rotate = |turn: f32| -> Vec2 {
        let (sin, cos) = turn.sin_cos();
        vec2(
            direction.x * cos - direction.y * sin,
            direction.x * sin + direction.y * cos,
        )
    };
    let left = head - rotate(HEAD_TURN) * head_length;
    let right = head - rotate(-HEAD_TURN) * head_length;
    ui.painter().line_segment([head, left], stroke);
    ui.painter().line_segment([head, right], stroke);
}
