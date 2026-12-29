//! The picture that follows the pointer.

use crate::DragError;

/// The largest width or height in pixels. A drag picture is a thumbnail, and
/// the limit keeps every size within the window system's integers.
const MAX_EDGE: u32 = 2048;

/// A picture that follows the pointer during a drag.
#[derive(Clone, PartialEq)]
pub struct DragImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale: f32,
    pub(crate) offset: (i32, i32),
    pub(crate) rgba: Vec<u8>,
}

impl DragImage {
    /// Takes `width` × `height` pixels as RGBA bytes with premultiplied alpha.
    ///
    /// `scale` is the number of pixels per point. `offset` is the distance in
    /// points from the pointer to the top left corner of the picture.
    ///
    /// # Errors
    ///
    /// Returns [`DragError::BadImage`] when a side is zero or too long, when
    /// the byte count does not match the size, or when the scale is not a
    /// positive number.
    pub fn new(
        width: u32,
        height: u32,
        scale: f32,
        offset: (i32, i32),
        rgba: Vec<u8>,
    ) -> Result<Self, DragError> {
        let edges = 1..=MAX_EDGE;
        let fits = edges.contains(&width)
            && edges.contains(&height)
            && rgba.len() as u64 == u64::from(width) * u64::from(height) * 4;
        if !fits || !scale.is_finite() || scale <= 0.0 {
            return Err(DragError::BadImage);
        }
        Ok(Self {
            width,
            height,
            scale,
            offset,
            rgba,
        })
    }
}

impl std::fmt::Debug for DragImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("scale", &self.scale)
            .field("offset", &self.offset)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, scale: f32, bytes: usize) -> Result<DragImage, DragError> {
        DragImage::new(width, height, scale, (0, 0), vec![0; bytes])
    }

    #[test]
    fn a_picture_with_matching_bytes_is_accepted() {
        assert!(image(3, 2, 1.5, 24).is_ok());
    }

    #[test]
    fn a_wrong_byte_count_is_refused() {
        assert!(matches!(image(3, 2, 1.0, 23), Err(DragError::BadImage)));
    }

    #[test]
    fn an_empty_or_oversized_side_is_refused() {
        assert!(matches!(image(0, 2, 1.0, 0), Err(DragError::BadImage)));
        assert!(matches!(
            image(2049, 1, 1.0, 2049 * 4),
            Err(DragError::BadImage)
        ));
    }

    #[test]
    fn a_scale_that_is_not_positive_is_refused() {
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(matches!(image(1, 1, scale, 4), Err(DragError::BadImage)));
        }
    }
}
