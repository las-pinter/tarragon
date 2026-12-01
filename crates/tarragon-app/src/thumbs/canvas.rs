//! The canvas side of the thumbnail pipeline: the images a canvas asked for
//! and the split of one result between the canvas and the gallery.

use std::collections::HashSet;
use std::path::PathBuf;

use image::RgbaImage;
use tarragon_core::tier::Tier;

use crate::pipeline::{ThumbError, ThumbResult};

use super::{Slot, Thumbs};

/// One image the canvas asked for.
pub struct CanvasResult {
    /// The source path.
    pub key: PathBuf,
    /// The requested tier.
    pub tier: Tier,
    /// The image at that tier, or the failure.
    pub image: Result<RgbaImage, ThumbError>,
    /// The pixel size of the original after a fresh render. A cache hit gives
    /// none, because the stored row already gave it at the open. The canvas
    /// fits a URL item from it when the image crate cannot read the header.
    pub dimensions: Option<(u32, u32)>,
}

/// Split one result into the canvas image and the gallery feed's copy.
///
/// A path the canvas paints always gives the canvas its image. The gallery
/// still gets a 320 image, because its tile of the same path may have lost
/// its texture and asked for the job that produced this result. A result the
/// canvas does not want goes to the gallery alone.
pub(super) fn route(result: ThumbResult, on_canvas: bool) -> (Option<CanvasResult>, ThumbResult) {
    if !on_canvas {
        return (None, result);
    }
    if result.tier == Tier::Thumb320 {
        let canvas = CanvasResult {
            key: result.key.clone(),
            tier: result.tier,
            image: result.outcome.clone(),
            dimensions: result.dimensions,
        };
        return (Some(canvas), result);
    }
    let ThumbResult {
        generation,
        key,
        outcome,
        tier,
        tier_image,
        dimensions,
    } = result;
    let canvas = match tier_image {
        Some(image) => CanvasResult {
            key: key.clone(),
            tier,
            image: Ok(image),
            dimensions,
        },
        // A wanted tier without its image falls back to the 320 image. The
        // tier says 320, so the canvas asks for the wanted tier again.
        None => CanvasResult {
            key: key.clone(),
            tier: Tier::Thumb320,
            image: outcome.clone(),
            dimensions,
        },
    };
    let feed = ThumbResult {
        generation,
        key,
        outcome,
        // The feed holds the 320 image the outcome carries.
        tier: Tier::Thumb320,
        tier_image: None,
        dimensions,
    };
    (Some(canvas), feed)
}

impl Thumbs {
    /// Set the source paths the open canvas paints.
    pub fn set_canvas_keys(&mut self, keys: HashSet<PathBuf>) {
        self.canvas_keys = keys;
    }

    /// Queue a canvas image at `tier`. It returns false while an open holds
    /// the pipeline; the caller asks again next frame.
    pub fn request_canvas(&mut self, path: PathBuf, tier: Tier) -> bool {
        let Slot::Idle(pipeline) = &mut self.slot else {
            return false;
        };
        let wanted = pipeline.request_canvas(path, tier);
        if wanted {
            (self.repaint)();
        }
        wanted
    }

    /// The canvas results since the last call.
    pub fn take_canvas_results(&mut self) -> Vec<CanvasResult> {
        std::mem::take(&mut self.canvas_results)
    }
}
