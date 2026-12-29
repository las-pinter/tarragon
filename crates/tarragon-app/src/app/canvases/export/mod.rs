//! PNG export of the open board.
//!
//! The export plans the items once, before the save dialog opens, so the file
//! holds what the user saw when they chose a scale. The plan is composed on a
//! worker thread: images come from the cache tier the scale needs, text from
//! the egui font atlas, and the drawings are rasterized here.

mod app;
pub(in crate::app) mod render;
#[cfg(test)]
mod tests;

pub(crate) use render::Failure;

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use eframe::egui::{Color32, Pos2, Rect, pos2};
use tarragon_ui::canvas::{head_length, turned_bounds};
use tarragon_ui::tokens;

/// The most pixels one export may compose. A larger board at that scale is
/// refused with a notice instead of exhausting memory.
const MAX_PIXELS: u64 = 32_000_000;
/// The extension of an exported file.
const EXTENSION: &str = "png";

/// The reason an export cannot start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// No canvas is open.
    NoCanvas,
    /// The chosen items hold nothing to paint.
    Empty,
    /// The board at this scale would hold too many pixels.
    TooLarge,
}

impl Stop {
    /// The notice line for this stop.
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::NoCanvas => "Open a canvas to export it",
            Self::Empty => "Nothing to export",
            Self::TooLarge => "The board is too large at this scale",
        }
    }
}

/// One planned image and the file its pixels come from.
pub(super) struct SceneImage {
    /// The frame before rotation, in scene points.
    pub(super) rect: Rect,
    /// Clockwise rotation about the frame centre, in radians.
    pub(super) rotation: f32,
    /// The crop window with the flips applied, as fractions of the source.
    pub(super) uv: Rect,
    /// The stored file, or none while the item has no readable source.
    pub(super) source: Option<PathBuf>,
}

/// One item the export paints, in scene points and document order.
pub(super) enum SceneItem {
    /// A picture, or its placeholder when `source` is none.
    Image(SceneImage),
    /// A text label.
    Text {
        /// The frame before rotation.
        rect: Rect,
        /// The text.
        text: String,
        /// The font size in scene points.
        points: f32,
        /// The text colour.
        ink: Color32,
    },
    /// A sticky note.
    Sticky {
        /// The frame.
        rect: Rect,
        /// The note text.
        text: String,
        /// The text colour and the tint of the note.
        ink: Color32,
    },
    /// A pen stroke.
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
        /// The frame.
        rect: Rect,
    },
}

/// The items and the scene box an export composes, at its scale.
pub(super) struct Scene {
    /// The items in document order.
    pub(super) items: Vec<SceneItem>,
    /// The scene box the image covers.
    pub(super) bounds: Rect,
    /// The image pixels per scene point.
    pub(super) scale: f32,
}

impl Scene {
    /// The image size in pixels.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the size is at least one pixel and non-negative"
    )]
    pub(super) fn pixel_size(&self) -> (u32, u32) {
        let width = (self.bounds.width() * self.scale).ceil().max(1.0);
        let height = (self.bounds.height() * self.scale).ceil().max(1.0);
        (width as u32, height as u32)
    }

    /// Whether the image size stays within [`MAX_PIXELS`].
    pub(super) fn within_cap(&self) -> bool {
        let (width, height) = self.pixel_size();
        u64::from(width) * u64::from(height) <= MAX_PIXELS
    }

    /// Map a scene point into image pixels.
    pub(super) fn to_pixels(&self, point: Pos2) -> Pos2 {
        pos2(
            (point.x - self.bounds.min.x) * self.scale,
            (point.y - self.bounds.min.y) * self.scale,
        )
    }
}

/// The export planned before the save dialog opened.
pub(crate) struct Pending {
    scene: Scene,
    /// The full-tier edge cap when the plan was made, for the files the
    /// export decodes through the renderer.
    edge_cap: u32,
}

/// The running export's answer.
pub(crate) type Job = Receiver<Result<PathBuf, Failure>>;

/// The scene box every item occupies, or none when nothing paints.
pub(super) fn scene_bounds(items: &[SceneItem]) -> Option<Rect> {
    let mut bounds = Rect::NOTHING;
    for item in items {
        let frame = match item {
            SceneItem::Image(image) => turned_bounds(image.rect, image.rotation),
            SceneItem::Text { rect, .. } | SceneItem::Sticky { rect, .. } => *rect,
            SceneItem::Stroke { points, width, .. } => points_bounds(points).expand(width / 2.0),
            SceneItem::Arrow {
                from, to, width, ..
            } => Rect::from_two_pos(scene_point(*from), scene_point(*to))
                .expand(head_length(*width) + width / 2.0),
            SceneItem::Line {
                from, to, width, ..
            } => Rect::from_two_pos(scene_point(*from), scene_point(*to)).expand(width / 2.0),
            SceneItem::Rect { rect, width, .. } => rect.expand(width / 2.0),
        };
        if frame.is_positive() {
            bounds = bounds.union(frame);
        }
    }
    bounds.is_positive().then_some(bounds)
}

/// The box a stroke's points occupy.
fn points_bounds(points: &[[f32; 2]]) -> Rect {
    let Some(first) = points.first() else {
        return Rect::NOTHING;
    };
    let mut min = scene_point(*first);
    let mut max = min;
    for point in points {
        min.x = min.x.min(point[0]);
        min.y = min.y.min(point[1]);
        max.x = max.x.max(point[0]);
        max.y = max.y.max(point[1]);
    }
    Rect::from_min_max(min, max)
}

/// A scene point as a board position.
pub(super) fn scene_point(point: [f32; 2]) -> Pos2 {
    pos2(point[0], point[1])
}

/// The suggested file name of the export of `canvas`.
fn export_name(canvas: &Path) -> String {
    let stem = canvas.file_stem().map_or_else(
        || "canvas".to_owned(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    format!("{stem}.{EXTENSION}")
}

/// The board colour behind the items.
pub(super) const BACKGROUND: Color32 = tokens::BG_PRIMARY;
