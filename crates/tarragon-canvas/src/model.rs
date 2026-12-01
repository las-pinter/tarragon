//! The canvas document and its item kinds.

use serde::{Deserialize, Serialize};

/// The canvas document: its items in z order, bottom first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    /// The items, bottom first, so the last one paints on top.
    pub items: Vec<Item>,
}

/// One item on the board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Where the item sits and how it is turned.
    pub transform: Transform,
    /// A locked item ignores moves and resizes.
    #[serde(default)]
    pub locked: bool,
    /// The item's contents.
    pub kind: ItemKind,
}

/// Where an image item reads its pixels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImageSource {
    /// An absolute path on this machine.
    Path {
        /// The path as text. A non-UTF-8 path cannot be stored.
        path: String,
    },
    /// A URL source. The link store downloads it once and the board shows
    /// the stored file.
    Url {
        /// The URL text.
        url: String,
    },
}

/// The kinds of item a canvas holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemKind {
    /// A picture, from a local path or a URL.
    Image {
        /// The pixels to show.
        source: ImageSource,
    },
    /// A text label.
    Text {
        /// The text.
        text: String,
        /// One of the four size presets.
        size: TextSize,
        /// The text colour.
        ink: Ink,
    },
    /// A sticky note.
    Sticky {
        /// The note text.
        text: String,
        /// The note colour.
        ink: Ink,
    },
    /// A smoothed pen stroke.
    Stroke {
        /// The stroke colour.
        ink: Ink,
        /// The stroke width in scene points.
        width: f32,
        /// The points in scene coordinates.
        points: Vec<[f32; 2]>,
    },
    /// An arrow between two scene points.
    Arrow {
        /// The arrow colour.
        ink: Ink,
        /// The stroke width in scene points.
        width: f32,
        /// The tail, in scene coordinates.
        from: [f32; 2],
        /// The head, in scene coordinates.
        to: [f32; 2],
    },
    /// A line between two scene points.
    Line {
        /// The line colour.
        ink: Ink,
        /// The stroke width in scene points.
        width: f32,
        /// One end, in scene coordinates.
        from: [f32; 2],
        /// The other end, in scene coordinates.
        to: [f32; 2],
    },
    /// A rectangle outline around the item's transform.
    Rect {
        /// The outline colour.
        ink: Ink,
        /// The outline width in scene points.
        width: f32,
    },
}

/// The four text size presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    /// Small.
    S,
    /// Medium.
    M,
    /// Large.
    L,
    /// Extra large.
    Xl,
}

/// A colour with alpha, as sRGB bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ink {
    /// The colour as red, green, blue, alpha.
    pub rgba: [u8; 4],
}

/// Where an item sits, how big it is, and how it is turned.
///
/// `pos` and `size` are in scene points. Rotation is clockwise about the item
/// centre. Flip and crop are display only: the source file is never changed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// The top-left corner before rotation, in scene points.
    pub pos: [f32; 2],
    /// The unrotated size, in scene points.
    pub size: [f32; 2],
    /// Clockwise rotation in radians about the item centre.
    pub rotation: f32,
    /// Mirror across the vertical axis.
    #[serde(default)]
    pub flip_h: bool,
    /// Mirror across the horizontal axis.
    #[serde(default)]
    pub flip_v: bool,
    /// The visible part, as fractions of the size.
    #[serde(default)]
    pub crop: Option<Crop>,
}

impl Transform {
    /// An item at `pos` with `size`, unrotated, unflipped, and uncropped.
    #[must_use]
    pub const fn new(pos: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            pos,
            size,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            crop: None,
        }
    }
}

/// The visible part of an image, as fractions of its size.
///
/// The values are in `0.0 ..= 1.0`, measured from the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    /// The left edge, as a fraction of the width.
    pub x: f32,
    /// The top edge, as a fraction of the height.
    pub y: f32,
    /// The visible width, as a fraction of the full width.
    pub width: f32,
    /// The visible height, as a fraction of the full height.
    pub height: f32,
}
