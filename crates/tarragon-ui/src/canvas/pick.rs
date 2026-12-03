//! One view over every item the selection acts on: images, text items and
//! notes, and drawings. Each kind answers the same questions: where it sits,
//! whether a point hits it, and whether a selection rectangle meets it.

use egui::{Rect, pos2, vec2};
use tarragon_canvas::fit_point;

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

    /// Whether a corner drag resizes the item. An arrow or a line moves its
    /// ends instead.
    pub(super) fn resizes(&self) -> bool {
        match self.shape {
            Shape::Image(_) | Shape::Text(_) => true,
            Shape::Drawing(row) => row.ends().is_none(),
        }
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

    /// The frame of an item: its end drag or move preview, else its own.
    pub(super) fn pick_frame(&self, pick: &Pick<'_>) -> (Rect, f32) {
        if let Shape::Drawing(row) = pick.shape
            && self.end_drag.is_some()
        {
            return (self.live_line(row).bounds(), 0.0);
        }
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

    /// A copy of the row with every point passed through `map`.
    fn mapped(&self, map: impl Fn([f32; 2]) -> [f32; 2]) -> Self {
        let kind = match &self.kind {
            DrawingKind::Stroke { ink, width, points } => DrawingKind::Stroke {
                ink: *ink,
                width: *width,
                points: points.iter().copied().map(&map).collect(),
            },
            DrawingKind::Arrow {
                ink,
                width,
                from,
                to,
            } => DrawingKind::Arrow {
                ink: *ink,
                width: *width,
                from: map(*from),
                to: map(*to),
            },
            DrawingKind::Line {
                ink,
                width,
                from,
                to,
            } => DrawingKind::Line {
                ink: *ink,
                width: *width,
                from: map(*from),
                to: map(*to),
            },
            DrawingKind::Rect { ink, width, rect } => {
                let min = map([rect.min.x, rect.min.y]);
                let max = map([rect.max.x, rect.max.y]);
                DrawingKind::Rect {
                    ink: *ink,
                    width: *width,
                    rect: Rect::from_min_max(pos2(min[0], min[1]), pos2(max[0], max[1])),
                }
            }
        };
        Self {
            item: self.item,
            kind,
            locked: self.locked,
        }
    }

    /// The row fitted into the box a gesture preview gives it: its points
    /// scale from the box they span to the new one, and an axis they do not
    /// span keeps its offsets, as in the model.
    pub(in crate::canvas) fn fitted_to(&self, transform: &ItemTransform) -> Self {
        let bounds = self.bounds();
        let origin = [bounds.min.x, bounds.min.y];
        let span = [bounds.width(), bounds.height()];
        self.mapped(|point| fit_point(point, origin, span, transform.pos, transform.size))
    }

    /// The tail and head of an arrow or a line.
    pub(in crate::canvas) fn ends(&self) -> Option<([f32; 2], [f32; 2])> {
        match &self.kind {
            DrawingKind::Arrow { from, to, .. } | DrawingKind::Line { from, to, .. } => {
                Some((*from, *to))
            }
            DrawingKind::Stroke { .. } | DrawingKind::Rect { .. } => None,
        }
    }

    /// A copy of an arrow or a line with new ends; any other kind as it is.
    pub(in crate::canvas) fn with_ends(&self, from: [f32; 2], to: [f32; 2]) -> Self {
        let mut row = self.clone();
        if let DrawingKind::Arrow {
            from: tail,
            to: head,
            ..
        }
        | DrawingKind::Line {
            from: tail,
            to: head,
            ..
        } = &mut row.kind
        {
            *tail = from;
            *head = to;
        }
        row
    }
}
