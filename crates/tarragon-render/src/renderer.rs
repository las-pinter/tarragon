//! The renderer function type shared by all format back ends.
//!
//! A renderer returns a `DynamicImage` with its EXIF orientation applied. The
//! render crate does not depend on egui. The UI calls `to_rgba8()` at texture
//! upload.

use std::path::Path;

use image::DynamicImage;
use tarragon_core::error::RenderError;

/// A decoded image with the EXIF orientation applied.
///
/// The render boundary hands off one type: `CacheStore::write_all` takes
/// `&DynamicImage` directly, and the UI converts to RGBA8 with `to_rgba8()` at
/// texture upload.
pub type RenderedImage = DynamicImage;

/// What a renderer may tune.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderOptions {
    /// The most pixels on the longest edge of the result. Only the PSD
    /// renderer honors it today; the other formats share fixed size limits,
    /// and the cache tiers cap their results.
    pub edge_cap: u32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            edge_cap: tarragon_psd::FULL_TIER_MAX_EDGE,
        }
    }
}

/// A renderer: read `path` and return an oriented image, or a typed error.
///
/// The signature is small on purpose. The cache store owns the tier scaling,
/// and `edge_cap` carries the caller's longest-edge limit to the formats that
/// honor one. A renderer that cannot honor the cap ignores it and returns the
/// size its format gives.
pub type Renderer = fn(&Path, &RenderOptions) -> Result<RenderedImage, RenderError>;
