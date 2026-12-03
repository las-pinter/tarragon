//! The drawing tools: the pen, the arrow, the line, the rectangle, and the
//! eraser.

use egui::{Color32, Rect, Ui, pos2, vec2};
use tarragon_canvas::ItemKind;

use super::{CanvasEvent, CanvasView, Tool};

mod geometry;
mod paint;

pub(super) use geometry::{corners_bounds, drawing_hit, points_bounds};
use geometry::{gap, smooth_stroke};
pub use paint::HEAD_TURN as ARROW_HEAD_TURN;
pub(super) use paint::{paint_drag, paint_drawing};

/// The arrow head length as a multiple of the stroke width.
const HEAD_SCALE: f32 = 4.0;
/// The shortest arrow head, in scene points.
const HEAD_MIN: f32 = 10.0;

/// The length an arrow head reaches back from its tip, in scene points.
#[must_use]
pub fn head_length(width: f32) -> f32 {
    (width * HEAD_SCALE).max(HEAD_MIN)
}

/// One drawing item the board paints, in scene points.
#[derive(Clone)]
pub struct CanvasDrawingRow {
    /// The index of the item in the document.
    pub item: usize,
    /// The drawing.
    pub kind: DrawingKind,
    /// Whether the item is locked (it ignores moves).
    pub locked: bool,
}

impl CanvasDrawingRow {
    /// The axis-aligned box the drawing's paint can reach, padded by its
    /// width; empty for a stroke with no points.
    pub(in crate::canvas) fn frame(&self) -> Rect {
        let (rect, width) = match &self.kind {
            DrawingKind::Stroke { points, width, .. } => {
                if points.is_empty() {
                    return Rect::NOTHING;
                }
                let (min, size) = points_bounds(points);
                (
                    Rect::from_min_size(pos2(min[0], min[1]), vec2(size[0], size[1])),
                    *width,
                )
            }
            DrawingKind::Arrow {
                from, to, width, ..
            } => (
                Rect::from_two_pos(pos2(from[0], from[1]), pos2(to[0], to[1]))
                    .expand(head_length(*width)),
                *width,
            ),
            DrawingKind::Line {
                from, to, width, ..
            } => (
                Rect::from_two_pos(pos2(from[0], from[1]), pos2(to[0], to[1])),
                *width,
            ),
            DrawingKind::Rect { rect, width, .. } => (*rect, *width),
        };
        rect.expand(width / 2.0)
    }
}

/// The drawing kinds the board paints.
#[derive(Clone)]
pub enum DrawingKind {
    /// A smoothed pen stroke.
    Stroke {
        /// The stroke colour.
        ink: Color32,
        /// The width in scene points.
        width: f32,
        /// The points in scene coordinates.
        points: Vec<[f32; 2]>,
    },
    /// An arrow between two scene points.
    Arrow {
        /// The arrow colour.
        ink: Color32,
        /// The width in scene points.
        width: f32,
        /// The tail.
        from: [f32; 2],
        /// The head.
        to: [f32; 2],
    },
    /// A line between two scene points.
    Line {
        /// The line colour.
        ink: Color32,
        /// The width in scene points.
        width: f32,
        /// One end.
        from: [f32; 2],
        /// The other end.
        to: [f32; 2],
    },
    /// A rectangle outline.
    Rect {
        /// The outline colour.
        ink: Color32,
        /// The outline width in scene points.
        width: f32,
        /// The rectangle in scene points.
        rect: Rect,
    },
}

/// The drawing a drag is building, painted as its preview.
pub(super) enum DrawingDrag {
    /// The pen points collected so far.
    Stroke(Vec<[f32; 2]>),
    /// The two corners of an arrow, a line, or a rectangle.
    Shape {
        /// The first corner.
        from: [f32; 2],
        /// The pointer corner.
        to: [f32; 2],
    },
}

/// The two stroke widths, in scene points.
pub(super) const WIDTHS: [f32; 2] = [2.0, 4.0];
/// The minimum gap between collected pen points, in scene points.
const MIN_STEP: f32 = 1.5;
/// How close the eraser must come to a drawing, in screen points.
const ERASE_TOLERANCE: f32 = 8.0;
/// The shortest arrow or rectangle a drag stores, in scene points.
const MIN_SHAPE: f32 = 4.0;

/// The pointer state of one frame, in scene points.
#[derive(Clone, Copy)]
struct Pointer {
    /// A primary press this frame.
    pressed: bool,
    /// The primary button held this frame.
    down: bool,
    /// The pointer in scene points.
    point: [f32; 2],
}

impl CanvasView {
    /// Read pointer input for the drawing tools.
    pub(super) fn draw_input(&mut self, ui: &Ui, response: &egui::Response) {
        if self.crop.is_some() || self.editor.is_some() {
            return;
        }
        let tool = self.tool;
        if !matches!(
            tool,
            Tool::Pen | Tool::Arrow | Tool::Line | Tool::Rect | Tool::Eraser
        ) {
            self.drawing = None;
            return;
        }
        let (pressed, down, released, pos, space) = ui.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.pointer.primary_released(),
                input.pointer.interact_pos(),
                input.key_down(egui::Key::Space),
            )
        });
        if space {
            // Space+drag pans; it never draws.
            self.drawing = None;
            return;
        }
        // The pointer can leave the board mid-drag; a release still finishes
        // the drag at its last collected point.
        let scene = pos.and_then(|pos| self.point_to_scene(pos));
        if released {
            match tool {
                Tool::Pen => self.finish_pen(ui, scene),
                Tool::Arrow | Tool::Line | Tool::Rect => self.finish_shape(ui, tool, scene),
                _ => {}
            }
            return;
        }
        let Some(point) = scene else {
            return;
        };
        if tool == Tool::Eraser {
            if pressed
                && response.hovered()
                && let Some(item) = self.erase_target(point)
            {
                self.events.push(CanvasEvent::Erase { item });
                ui.ctx().request_repaint();
            }
            return;
        }
        let pointer = Pointer {
            pressed,
            down,
            point,
        };
        match tool {
            Tool::Pen => self.collect_pen(ui, response, pointer),
            Tool::Arrow | Tool::Line | Tool::Rect => self.collect_shape(ui, response, pointer),
            _ => {}
        }
    }

    /// Collect the pen points while the button stays down.
    fn collect_pen(&mut self, ui: &Ui, response: &egui::Response, pointer: Pointer) {
        if pointer.pressed && response.hovered() {
            self.drawing = Some(DrawingDrag::Stroke(vec![pointer.point]));
        } else if pointer.down
            && let Some(DrawingDrag::Stroke(points)) = &mut self.drawing
            && points
                .last()
                .is_none_or(|last| gap(*last, pointer.point) >= MIN_STEP)
        {
            points.push(pointer.point);
            ui.ctx().request_repaint();
        }
    }

    /// Store the pen stroke where the button came up, or at its last point
    /// when the pointer left the board.
    fn finish_pen(&mut self, ui: &Ui, point: Option<[f32; 2]>) {
        if let Some(DrawingDrag::Stroke(points)) = &mut self.drawing
            && let Some(point) = point
            && points
                .last()
                .is_some_and(|last| gap(*last, point) >= MIN_STEP)
        {
            points.push(point);
        }
        let Some(DrawingDrag::Stroke(points)) = self.drawing.take() else {
            return;
        };
        if points.len() < 2 {
            return;
        }
        let points = smooth_stroke(&points);
        let (at, size) = points_bounds(&points);
        self.events.push(CanvasEvent::AddDrawing {
            kind: ItemKind::Stroke {
                ink: ink(self.ink),
                width: self.stroke_width,
                points,
            },
            at,
            size,
        });
        ui.ctx().request_repaint();
    }

    /// Collect the two corners while the button stays down.
    fn collect_shape(&mut self, ui: &Ui, response: &egui::Response, pointer: Pointer) {
        if pointer.pressed && response.hovered() {
            self.drawing = Some(DrawingDrag::Shape {
                from: pointer.point,
                to: pointer.point,
            });
        } else if pointer.down
            && let Some(DrawingDrag::Shape { to, .. }) = &mut self.drawing
            && gap(*to, pointer.point) >= MIN_STEP
        {
            *to = pointer.point;
            ui.ctx().request_repaint();
        }
    }

    /// Store the arrow or rectangle where the button came up.
    fn finish_shape(&mut self, ui: &Ui, tool: Tool, point: Option<[f32; 2]>) {
        if let Some(DrawingDrag::Shape { to, .. }) = &mut self.drawing
            && let Some(point) = point
        {
            *to = point;
        }
        let Some(DrawingDrag::Shape { from, to }) = self.drawing.take() else {
            return;
        };
        if gap(from, to) < MIN_SHAPE {
            return;
        }
        let (at, size) = corners_bounds(from, to);
        let kind = match tool {
            Tool::Arrow => ItemKind::Arrow {
                ink: ink(self.ink),
                width: self.stroke_width,
                from,
                to,
            },
            Tool::Line => ItemKind::Line {
                ink: ink(self.ink),
                width: self.stroke_width,
                from,
                to,
            },
            _ => ItemKind::Rect {
                ink: ink(self.ink),
                width: self.stroke_width,
            },
        };
        self.events.push(CanvasEvent::AddDrawing { kind, at, size });
        ui.ctx().request_repaint();
    }

    /// The topmost drawing under a scene point, if any.
    ///
    /// The eraser acts on a press. A drag removes nothing further, because the
    /// app renumbers the items after each removal and a second hit could name
    /// a different drawing. Covering images and text are ignored: the eraser
    /// takes the topmost drawing, which can sit under them.
    fn erase_target(&self, point: [f32; 2]) -> Option<usize> {
        // The tolerance is a screen distance, so it stays the same at any
        // zoom.
        let tolerance = ERASE_TOLERANCE / self.zoom.max(f32::EPSILON);
        self.drawings
            .iter()
            .rev()
            .find(|row| drawing_hit(&row.kind, point, tolerance))
            .map(|row| row.item)
    }
}

/// The `Ink` a colour stores.
fn ink(colour: Color32) -> tarragon_canvas::Ink {
    tarragon_canvas::Ink {
        rgba: colour.to_srgba_unmultiplied(),
    }
}
