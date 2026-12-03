//! The canvas document model and its `.tcanvas` file format.
//!
//! This crate holds the data: items, transforms, the undo history, the board
//! geometry, the JSON format, and the atomic save. It has no GUI dependency;
//! the view and the wiring live in `tarragon-ui` and `tarragon-app`.

mod file;
mod geometry;
mod history;
mod item;
mod link;
mod model;

use std::path::PathBuf;

pub use file::{FORMAT_VERSION, is_temp_name, load, save, temp_path};
pub use geometry::{
    DROP_CELL_HEIGHT, DROP_GAP, Handle, MIN_CROP, MIN_SIZE, Placement, ROTATION_SNAP, clamp_crop,
    drop_grid, snap_rotation,
};
pub use history::Document;
pub use item::fit_point;
pub use link::image_url;
pub use model::{Canvas, Crop, ImageSource, Ink, Item, ItemKind, TextSize, Transform};

/// A canvas error.
#[derive(Debug, thiserror::Error)]
pub enum CanvasError {
    /// A file operation failed.
    #[error("canvas i/o failed at {path}: {source}")]
    Io {
        /// The path that failed.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// The bytes are not valid JSON for this format.
    #[error("canvas JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    /// The file was written by a newer format than this build understands.
    #[error("canvas format {found} is newer than this build supports ({supported})")]
    NewerFormat {
        /// The version written in the file.
        found: u32,
        /// The newest version this build reads.
        supported: u32,
    },
    /// An item holds a number JSON cannot store.
    #[error("canvas item {index} holds a non-finite number")]
    NonFinite {
        /// The position of the item in the list.
        index: usize,
    },
}
