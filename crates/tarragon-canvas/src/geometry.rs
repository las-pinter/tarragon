//! Pure geometry for the board: hits, resize, rotation snap, crop, and drops.
//!
//! Hit testing and resizing work in scene points. Rotation snapping takes and
//! returns radians, a crop takes and returns fractions of the item, and a drop
//! grid takes image aspects and returns placements in scene points. Rotation
//! is clockwise about the item centre, as [`Transform`] stores it.

use crate::model::{Crop, Transform};

/// The smallest size a resize keeps, in scene points.
pub const MIN_SIZE: f32 = 4.0;

/// One rotation snap step: 15 degrees in radians.
pub const ROTATION_SNAP: f32 = std::f32::consts::PI / 12.0;

/// The smallest visible part of a crop, as a fraction of the size.
pub const MIN_CROP: f32 = 0.05;

/// The common height of a dropped image grid, in scene points.
pub const DROP_CELL_HEIGHT: f32 = 160.0;

/// The room between two grid cells, in scene points.
pub const DROP_GAP: f32 = 8.0;

/// The corner a resize drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// The top-left corner.
    TopLeft,
    /// The top-right corner.
    TopRight,
    /// The bottom-left corner.
    BottomLeft,
    /// The bottom-right corner.
    BottomRight,
}

/// Where a drop puts one image: its top-left corner and size, in scene points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The top-left corner.
    pub pos: [f32; 2],
    /// The size, with the image aspect kept.
    pub size: [f32; 2],
}

impl Transform {
    /// Whether `point`, in scene points, falls inside the rotated item.
    ///
    /// The hit test uses the item frame, not the crop: a cropped-away edge
    /// still catches the pointer.
    #[must_use]
    pub fn contains(&self, point: [f32; 2]) -> bool {
        let [width, height] = self.size;
        let centre = [self.pos[0] + width / 2.0, self.pos[1] + height / 2.0];
        let offset = [point[0] - centre[0], point[1] - centre[1]];
        let local = rotate(offset, -self.rotation);
        local[0].abs() <= width / 2.0 && local[1].abs() <= height / 2.0
    }

    /// Return the transform after dragging `handle` by `delta` scene points.
    ///
    /// The opposite corner stays where it is. With `keep_aspect`, the width
    /// and height scale by one factor, so the aspect ratio holds. Both sides
    /// stay at least [`MIN_SIZE`].
    #[must_use]
    pub fn resize(&self, handle: Handle, delta: [f32; 2], keep_aspect: bool) -> Self {
        // A degenerate size behaves as the minimum, so the ratios stay finite.
        let width = self.size[0].max(MIN_SIZE);
        let height = self.size[1].max(MIN_SIZE);
        let (sign_x, sign_y) = match handle {
            Handle::TopLeft => (-1.0, -1.0),
            Handle::TopRight => (1.0, -1.0),
            Handle::BottomLeft => (-1.0, 1.0),
            Handle::BottomRight => (1.0, 1.0),
        };
        // The drag along the item's own axes.
        let local = rotate(delta, -self.rotation);
        let mut new_width = (width + sign_x * local[0]).max(MIN_SIZE);
        let mut new_height = (height + sign_y * local[1]).max(MIN_SIZE);
        if keep_aspect {
            // The axis the pointer moved along on proportionally drives the
            // scale; deriving from the unchanged axis would pin it at 1.
            if local[0].abs() / width >= local[1].abs() / height {
                new_height = (new_width * height / width).max(MIN_SIZE);
            } else {
                new_width = (new_height * width / height).max(MIN_SIZE);
            }
        }

        // The opposite corner keeps its world position.
        let centre = [self.pos[0] + width / 2.0, self.pos[1] + height / 2.0];
        let fixed_local = [-sign_x * width / 2.0, -sign_y * height / 2.0];
        let fixed = [
            centre[0] + rotate(fixed_local, self.rotation)[0],
            centre[1] + rotate(fixed_local, self.rotation)[1],
        ];
        let from_fixed = rotate(
            [sign_x * new_width / 2.0, sign_y * new_height / 2.0],
            self.rotation,
        );
        let new_centre = [fixed[0] + from_fixed[0], fixed[1] + from_fixed[1]];
        Self {
            pos: [
                new_centre[0] - new_width / 2.0,
                new_centre[1] - new_height / 2.0,
            ],
            size: [new_width, new_height],
            ..*self
        }
    }
}

/// Round `radians` to the nearest [`ROTATION_SNAP`] step.
#[must_use]
pub fn snap_rotation(radians: f32) -> f32 {
    (radians / ROTATION_SNAP).round() * ROTATION_SNAP
}

/// Clamp `crop` to the item bounds and keep a visible minimum.
///
/// The width and height stay at least [`MIN_CROP`] of the item, and the
/// window stays inside `0 % ..= 100 %` on both axes. A non-finite value is
/// replaced by the minimum width or height, or by a zero position, so a bad
/// number cannot reach a panic or a NaN.
#[must_use]
pub fn clamp_crop(crop: Crop) -> Crop {
    let clamped = |value: f32, min: f32, max: f32| {
        if value.is_finite() {
            value.clamp(min, max)
        } else {
            min
        }
    };
    let width = clamped(crop.width, MIN_CROP, 1.0);
    let height = clamped(crop.height, MIN_CROP, 1.0);
    Crop {
        x: clamped(crop.x, 0.0, 1.0 - width),
        y: clamped(crop.y, 0.0, 1.0 - height),
        width,
        height,
    }
}

/// Lay out a drop of images in a compact grid near `at`.
///
/// `aspects` are width over height for each image. Every image gets the same
/// height, [`DROP_CELL_HEIGHT`], and its width keeps the aspect. The columns
/// take the widest image, so the grid stays tidy. The count gives the column
/// count: `1 -> 1`, `5 -> 3`, `12 -> 4`. The grid's top-left corner is `at`.
/// A zero, negative, or non-finite aspect is taken as `1`.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "a drop holds far fewer than 2^24 images"
)]
pub fn drop_grid(at: [f32; 2], aspects: &[f32]) -> Vec<Placement> {
    if aspects.is_empty() {
        return Vec::new();
    }
    let aspects: Vec<f32> = aspects
        .iter()
        .map(|&aspect| {
            if aspect.is_finite() && aspect > 0.0 {
                aspect
            } else {
                1.0
            }
        })
        .collect();
    let mut columns = 1;
    while columns * columns < aspects.len() {
        columns += 1;
    }
    let widest = aspects.iter().copied().fold(0.0_f32, f32::max);
    let cell_width = DROP_CELL_HEIGHT * widest;
    aspects
        .iter()
        .enumerate()
        .map(|(index, aspect)| {
            let column = index % columns;
            let row = index / columns;
            Placement {
                pos: [
                    at[0] + column as f32 * (cell_width + DROP_GAP),
                    at[1] + row as f32 * (DROP_CELL_HEIGHT + DROP_GAP),
                ],
                size: [DROP_CELL_HEIGHT * aspect, DROP_CELL_HEIGHT],
            }
        })
        .collect()
}

/// Rotate `vector` clockwise by `radians`.
fn rotate(vector: [f32; 2], radians: f32) -> [f32; 2] {
    let (sin, cos) = radians.sin_cos();
    [
        vector[0] * cos - vector[1] * sin,
        vector[0] * sin + vector[1] * cos,
    ]
}

#[cfg(test)]
mod tests;
