//! One view over every item the selection acts on: images, text items and
//! notes, and drawings. Each kind answers the same questions: where it sits,
//! whether a point hits it, and whether a selection rectangle meets it.

use egui::{Rect, Vec2, pos2, vec2};

use super::ItemTransform;
use super::draw::{corners_bounds, drawing_hit, points_bounds};
use super::selection::{row_contains, turned_meets_band};
use super::{CanvasDrawingRow, CanvasImageRow, CanvasTextRow, CanvasView, DrawingKind};

/// How near a drawing's line a click must land, in screen points.
pub(super) const PICK_TOLERANCE: f32 = 6.0;

/// The row behind one pickable item.
#[derive(Clone, Copy)]
pub(super) enum Shape<'a> {
    /// A picture.
    Image(&'a CanvasImageRow),
    /// A text label or a sticky note.
    Text(&'a CanvasTextRow),
    /// A pen stroke, an arrow, a line, or a rectangle.
    Drawing(&'a CanvasDrawingRow),
}

/// One item the selection can act on.
#[derive(Clone, Copy)]
pub(super) struct Pick<'a> {
    /// The document index of the item.
    pub(super) item: usize,
    /// Whether the item ignores moves.
    pub(super) locked: bool,
    /// The row it paints from.
    pub(super) shape: Shape<'a>,
}

impl Pick<'_> {
    /// The frame a gesture starts from, and its rotation. A drawing's frame is
    /// the box its own points span.
    pub(super) fn frame(&self) -> (Rect, f32) {
        match self.shape {
            Shape::Image(row) => (row.rect, row.rotation),
            Shape::Text(row) => (row.rect, 0.0),
            Shape::Drawing(row) => (row.bounds(), 0.0),
        }
    }

    /// The transform a move starts from.
    pub(super) fn start(&self) -> ItemTransform {
        let (rect, rotation) = self.frame();
        ItemTransform {
            item: self.item,
            pos: [rect.min.x, rect.min.y],
            size: [rect.width(), rect.height()],
            rotation,
        }
    }

    /// Whether `point` hits the item. A drawing counts within `tolerance`
    /// scene points of its line, so a thin line can still be clicked.
    pub(super) fn contains(&self, point: [f32; 2], tolerance: f32) -> bool {
        match self.shape {
            Shape::Image(row) => row_contains(row, point),
            Shape::Text(row) => row.rect.contains(pos2(point[0], point[1])),
            Shape::Drawing(row) => {
                drawing_hit(&row.kind, point, tolerance + row.kind.width() / 2.0)
            }
        }
    }

    /// Whether the selection rectangle `band` meets the item.
    pub(super) fn meets(&self, band: Rect) -> bool {
        match self.shape {
            Shape::Image(row) => turned_meets_band(row, band),
            Shape::Text(row) => row.rect.intersects(band),
            Shape::Drawing(row) => row.bounds().intersects(band),
        }
    }

    /// Whether a corner drag resizes the item.
    pub(super) fn resizes(&self) -> bool {
        matches!(self.shape, Shape::Image(_) | Shape::Text(_))
    }

    /// Whether the item is a picture.
    pub(super) fn is_image(&self) -> bool {
        matches!(self.shape, Shape::Image(_))
    }
}

impl CanvasView {
    /// Every item the board shows, bottom first.
    pub(super) fn picks(&self) -> Vec<Pick<'_>> {
        let images = self.images.iter().map(|row| Pick {
            item: row.item,
            locked: row.locked,
            shape: Shape::Image(row),
        });
        let texts = self.texts.iter().map(|row| Pick {
            item: row.item,
            locked: row.locked,
            shape: Shape::Text(row),
        });
        let drawings = self.drawings.iter().map(|row| Pick {
            item: row.item,
            locked: row.locked,
            shape: Shape::Drawing(row),
        });
        let mut picks: Vec<Pick<'_>> = images.chain(texts).chain(drawings).collect();
        picks.sort_by_key(|pick| pick.item);
        picks
    }

    /// The single selected item when it is unlocked and resizes by its
    /// corners.
    pub(super) fn single_resizable(&self) -> Option<Pick<'_>> {
        if self.selection.len() != 1 {
            return None;
        }
        let pick = self.selected_picks().into_iter().next()?;
        (!pick.locked && pick.resizes()).then_some(pick)
    }

    /// The selected items, bottom first.
    pub(super) fn selected_picks(&self) -> Vec<Pick<'_>> {
        self.picks()
            .into_iter()
            .filter(|pick| self.selection.contains(&pick.item))
            .collect()
    }

    /// The document index of every item the board shows, in order.
    pub(super) fn every_item(&self) -> Vec<usize> {
        self.picks().into_iter().map(|pick| pick.item).collect()
    }

    /// The frame of an item: its move preview, else its own.
    pub(super) fn pick_frame(&self, pick: &Pick<'_>) -> (Rect, f32) {
        self.preview
            .get(&pick.item)
            .map_or_else(|| pick.frame(), ItemTransform::frame)
    }

    /// How near a drawing's line a click counts, in scene points.
    pub(super) fn pick_tolerance(&self) -> f32 {
        PICK_TOLERANCE / self.zoom.max(f32::EPSILON)
    }
}

impl DrawingKind {
    /// The line width, in scene points.
    pub(super) fn width(&self) -> f32 {
        match self {
            Self::Stroke { width, .. }
            | Self::Arrow { width, .. }
            | Self::Line { width, .. }
            | Self::Rect { width, .. } => *width,
        }
    }
}

impl CanvasDrawingRow {
    /// The box the drawing's own points span, without its line width.
    pub(in crate::canvas) fn bounds(&self) -> Rect {
        let (min, size) = match &self.kind {
            DrawingKind::Stroke { points, .. } => {
                if points.is_empty() {
                    return Rect::NOTHING;
                }
                points_bounds(points)
            }
            DrawingKind::Arrow { from, to, .. } | DrawingKind::Line { from, to, .. } => {
                corners_bounds(*from, *to)
            }
            DrawingKind::Rect { rect, .. } => return *rect,
        };
        Rect::from_min_size(pos2(min[0], min[1]), vec2(size[0], size[1]))
    }

    /// A copy of the row slid by `delta` scene points.
    pub(in crate::canvas) fn translated(&self, delta: Vec2) -> Self {
        let shift = |point: [f32; 2]| [point[0] + delta.x, point[1] + delta.y];
        let kind = match &self.kind {
            DrawingKind::Stroke { ink, width, points } => DrawingKind::Stroke {
                ink: *ink,
                width: *width,
                points: points.iter().copied().map(shift).collect(),
            },
            DrawingKind::Arrow {
                ink,
                width,
                from,
                to,
            } => DrawingKind::Arrow {
                ink: *ink,
                width: *width,
                from: shift(*from),
                to: shift(*to),
            },
            DrawingKind::Line {
                ink,
                width,
                from,
                to,
            } => DrawingKind::Line {
                ink: *ink,
                width: *width,
                from: shift(*from),
                to: shift(*to),
            },
            DrawingKind::Rect { ink, width, rect } => DrawingKind::Rect {
                ink: *ink,
                width: *width,
                rect: rect.translate(delta),
            },
        };
        Self {
            item: self.item,
            kind,
            locked: self.locked,
        }
    }

    /// The row moved to the place a move preview gives it, if any.
    pub(in crate::canvas) fn moved_to(&self, transform: &ItemTransform) -> Self {
        let bounds = self.bounds();
        self.translated(vec2(
            transform.pos[0] - bounds.min.x,
            transform.pos[1] - bounds.min.y,
        ))
    }
}
