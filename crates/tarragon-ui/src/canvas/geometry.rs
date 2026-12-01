//! Turned-frame geometry shared by the board, the selection, and the view
//! actions.

use egui::{Pos2, Rect};

/// The four corners of a frame, turned by `rotation` about its centre, in
/// scene points, starting at the top-left and going clockwise.
pub(super) fn corners_of(rect: Rect, rotation: f32) -> [[f32; 2]; 4] {
    let centre = rect.center();
    let half_width = rect.width() / 2.0;
    let half_height = rect.height() / 2.0;
    let (sin, cos) = rotation.sin_cos();
    let turn = |x: f32, y: f32| [centre.x + x * cos - y * sin, centre.y + x * sin + y * cos];
    [
        turn(-half_width, -half_height),
        turn(half_width, -half_height),
        turn(half_width, half_height),
        turn(-half_width, half_height),
    ]
}

/// The axis-aligned box a frame turned about its centre occupies.
#[must_use]
pub fn turned_bounds(rect: Rect, rotation: f32) -> Rect {
    if rotation == 0.0 {
        return rect;
    }
    let corners = corners_of(rect, rotation);
    Rect::from_points(&corners.map(|[x, y]| Pos2::new(x, y)))
}
