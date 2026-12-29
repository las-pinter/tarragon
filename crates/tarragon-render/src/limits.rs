//! Shared decode limits for every renderer.
//!
//! The `image` crate checks the dimension limits at the header, but
//! `DynamicImage::from_decoder` allocates `total_bytes()` with no allocation
//! check. This module applies both checks before the allocation, so a header
//! that claims a huge canvas becomes an error instead of an aborted process.

use std::io::{BufRead, Seek};
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use tarragon_core::error::RenderError;

use crate::renderer::RenderedImage;

/// The cap on the decoded buffer, in bytes.
///
/// A large valid source, such as a 16-bit TIFF or the merged canvas of a
/// painting, must still open.
const MAX_ALLOC_BYTES: u64 = 1024 * 1024 * 1024;
/// The cap on each side of a source, in pixels.
///
/// A source can be larger than the full tier: the cache store scales the
/// result down to it. The byte cap is the bound that prevents the abort; this
/// cap only stops absurd headers early.
const MAX_EDGE: u32 = 32_768;

/// Decode with the size limits applied, then apply the EXIF orientation.
///
/// The reader must have its format set or guessed.
pub(crate) fn decode_with_limits<R: BufRead + Seek>(
    path: &Path,
    mut reader: ImageReader<R>,
) -> Result<RenderedImage, RenderError> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC_BYTES);
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|source| decode_error(path, &source))?;
    // `from_decoder` allocates without a limit check, so check the size here.
    let total_bytes = decoder.total_bytes();
    if total_bytes > MAX_ALLOC_BYTES {
        return Err(RenderError::Decode {
            path: path.to_path_buf(),
            reason: format!(
                "the canvas needs {total_bytes} bytes, above the {MAX_ALLOC_BYTES} byte cap"
            ),
        });
    }
    // `decode()` does not apply orientation, so read the tag first.
    let orientation = decoder
        .orientation()
        .map_err(|source| decode_error(path, &source))?;
    let mut image =
        DynamicImage::from_decoder(decoder).map_err(|source| decode_error(path, &source))?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// Build a decode error from an image error.
fn decode_error(path: &Path, source: &image::ImageError) -> RenderError {
    RenderError::Decode {
        path: path.to_path_buf(),
        reason: source.to_string(),
    }
}
