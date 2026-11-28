//! Tests for the board geometry.

use std::f32::consts::{FRAC_PI_2, PI};

use super::{
    DROP_CELL_HEIGHT, DROP_GAP, Handle, MIN_CROP, MIN_SIZE, clamp_crop, drop_grid, snap_rotation,
};
use crate::model::{Crop, Transform};

/// The scene point `offset` away from the centre of a `100 x 50` item at the
/// origin.
fn point(offset: [f32; 2]) -> [f32; 2] {
    [50.0 + offset[0], 25.0 + offset[1]]
}

#[test]
fn a_rotated_item_hits_inside_its_edges_and_misses_outside() {
    let item = Transform {
        rotation: FRAC_PI_2,
        ..Transform::new([0.0, 0.0], [100.0, 50.0])
    };
    assert!(item.contains(point([0.0, 0.0])));
    // The local +x axis points down the scene after the clockwise turn.
    assert!(item.contains(point([0.0, 49.0])));
    assert!(!item.contains(point([0.0, 51.0])));
    // The local +y axis points left.
    assert!(item.contains(point([-24.0, 0.0])));
    assert!(!item.contains(point([-26.0, 0.0])));
    // The rotated corner sits at local (50, 25).
    assert!(item.contains(point([-25.0, 50.0])));
    assert!(!item.contains(point([-26.0, 51.0])));
}

#[test]
fn a_bottom_right_drag_grows_the_item_and_keeps_the_top_left() {
    let item = Transform::new([10.0, 10.0], [100.0, 50.0]);
    let resized = item.resize(Handle::BottomRight, [20.0, 10.0], false);
    assert_eq!(resized.pos, [10.0, 10.0]);
    assert_eq!(resized.size, [120.0, 60.0]);
}

#[test]
fn a_top_left_drag_moves_the_corner_and_keeps_the_bottom_right() {
    let item = Transform::new([10.0, 10.0], [100.0, 50.0]);
    let resized = item.resize(Handle::TopLeft, [-20.0, -10.0], false);
    assert_eq!(resized.pos, [-10.0, 0.0]);
    assert_eq!(resized.size, [120.0, 60.0]);
    assert!((resized.pos[0] + resized.size[0] - 110.0).abs() < 1e-5);
    assert!((resized.pos[1] + resized.size[1] - 60.0).abs() < 1e-5);
}

#[test]
fn a_rotated_resize_keeps_the_opposite_corner() {
    let item = Transform {
        rotation: FRAC_PI_2,
        ..Transform::new([0.0, 0.0], [100.0, 50.0])
    };
    // A scene drag down is the local +x axis, so the width grows.
    let resized = item.resize(Handle::BottomRight, [0.0, 20.0], false);
    assert!((resized.size[0] - 120.0).abs() < 1e-5);
    assert!((resized.size[1] - 50.0).abs() < 1e-5);
    // The old top-left corner was (75, -25); it is still the top-left.
    let (sin, cos) = FRAC_PI_2.sin_cos();
    let half = [resized.size[0] / 2.0, resized.size[1] / 2.0];
    let centre = [resized.pos[0] + half[0], resized.pos[1] + half[1]];
    let corner = [
        centre[0] + (-half[0]) * cos - (-half[1]) * sin,
        centre[1] + (-half[0]) * sin + (-half[1]) * cos,
    ];
    assert!((corner[0] - 75.0).abs() < 1e-5, "{corner:?}");
    assert!((corner[1] + 25.0).abs() < 1e-5, "{corner:?}");
}

#[test]
fn a_hit_test_uses_the_item_position() {
    let item = Transform::new([100.0, 40.0], [100.0, 50.0]);
    assert!(item.contains([150.0, 65.0]));
    assert!(item.contains([101.0, 41.0]));
    assert!(!item.contains([50.0, 25.0]));
}

#[test]
fn a_rotated_aspect_lock_keeps_the_ratio_and_the_corner() {
    let item = Transform {
        rotation: FRAC_PI_2,
        ..Transform::new([0.0, 0.0], [100.0, 50.0])
    };
    // The scene drag down is the local +x axis, so the width drives the scale.
    let resized = item.resize(Handle::BottomRight, [0.0, 20.0], true);
    assert!((resized.size[0] - 120.0).abs() < 1e-5);
    assert!((resized.size[1] - 60.0).abs() < 1e-5);
    assert!((resized.size[0] / resized.size[1] - 2.0).abs() < 1e-5);
    let (sin, cos) = FRAC_PI_2.sin_cos();
    let half = [resized.size[0] / 2.0, resized.size[1] / 2.0];
    let centre = [resized.pos[0] + half[0], resized.pos[1] + half[1]];
    let corner = [
        centre[0] + (-half[0]) * cos - (-half[1]) * sin,
        centre[1] + (-half[0]) * sin + (-half[1]) * cos,
    ];
    assert!((corner[0] - 75.0).abs() < 1e-5, "{corner:?}");
    assert!((corner[1] + 25.0).abs() < 1e-5, "{corner:?}");
}

#[test]
fn shift_keeps_the_aspect_ratio() {
    let item = Transform::new([0.0, 0.0], [100.0, 50.0]);
    let resized = item.resize(Handle::BottomRight, [20.0, 0.0], true);
    assert_eq!(resized.size, [120.0, 60.0]);
    assert!((resized.size[0] / resized.size[1] - 2.0).abs() < 1e-5);

    // A height-dominant drag grows both sides from the height.
    let resized = item.resize(Handle::BottomRight, [0.0, 20.0], true);
    assert_eq!(resized.size, [140.0, 70.0]);

    // An inward drag along one axis shrinks both sides.
    let resized = item.resize(Handle::BottomRight, [-20.0, 0.0], true);
    assert_eq!(resized.size, [80.0, 40.0]);
    let resized = item.resize(Handle::BottomRight, [0.0, -10.0], true);
    assert_eq!(resized.size, [80.0, 40.0]);
    // The larger proportional move drives the scale.
    let resized = item.resize(Handle::BottomRight, [-30.0, -5.0], true);
    assert_eq!(resized.size, [70.0, 35.0]);
}

#[test]
fn a_resize_keeps_a_minimum_size() {
    let item = Transform::new([0.0, 0.0], [100.0, 50.0]);
    let resized = item.resize(Handle::BottomRight, [-500.0, -500.0], false);
    assert_eq!(resized.size, [MIN_SIZE, MIN_SIZE]);
}

#[test]
fn rotation_snaps_to_fifteen_degrees() {
    let degree = PI / 180.0;
    assert!(snap_rotation(7.0 * degree).abs() < 1e-6);
    assert!((snap_rotation(8.0 * degree) - 15.0 * degree).abs() < 1e-6);
    assert!((snap_rotation(22.0 * degree) - 15.0 * degree).abs() < 1e-6);
    assert!((snap_rotation(23.0 * degree) - 30.0 * degree).abs() < 1e-6);
    assert!((snap_rotation(-8.0 * degree) + 15.0 * degree).abs() < 1e-6);
}

#[test]
fn a_crop_stays_inside_the_item_with_a_minimum_visible_part() {
    let clamped = clamp_crop(Crop {
        x: -0.2,
        y: 0.9,
        width: 0.5,
        height: 0.5,
    });
    assert!((clamped.x).abs() < 1e-6);
    assert!((clamped.y - 0.5).abs() < 1e-6);
    assert!((clamped.width - 0.5).abs() < 1e-6);
    assert!((clamped.height - 0.5).abs() < 1e-6);

    let clamped = clamp_crop(Crop {
        x: 0.0,
        y: 0.0,
        width: 2.0,
        height: -1.0,
    });
    assert!((clamped.width - 1.0).abs() < 1e-6);
    assert!((clamped.height - MIN_CROP).abs() < 1e-6);

    // A bad number becomes the minimum size or a zero position.
    let clamped = clamp_crop(Crop {
        x: f32::NAN,
        y: 0.5,
        width: f32::NAN,
        height: 0.5,
    });
    assert!((clamped.x).abs() < 1e-6);
    assert!((clamped.width - MIN_CROP).abs() < 1e-6);
    assert!((clamped.y - 0.5).abs() < 1e-6);
    assert!((clamped.height - 0.5).abs() < 1e-6);
}

#[test]
fn one_image_lands_at_the_drop_point() {
    let grid = drop_grid([30.0, 40.0], &[2.0]);
    assert_eq!(grid.len(), 1);
    assert_eq!(grid[0].pos, [30.0, 40.0]);
    assert_eq!(grid[0].size, [DROP_CELL_HEIGHT * 2.0, DROP_CELL_HEIGHT]);
}

#[test]
fn five_images_fill_three_columns_of_one_height() {
    let grid = drop_grid([0.0, 0.0], &[1.0; 5]);
    let cell = DROP_CELL_HEIGHT + DROP_GAP;
    assert_eq!(grid.len(), 5);
    assert_eq!(grid[0].pos, [0.0, 0.0]);
    assert_eq!(grid[1].pos, [cell, 0.0]);
    assert_eq!(grid[2].pos, [2.0 * cell, 0.0]);
    assert_eq!(grid[3].pos, [0.0, cell]);
    assert_eq!(grid[4].pos, [cell, cell]);
    for placement in &grid {
        assert_eq!(placement.size[1], DROP_CELL_HEIGHT);
    }
}

#[test]
fn twelve_images_fill_four_columns() {
    let grid = drop_grid([0.0, 0.0], &[1.0; 12]);
    let cell = DROP_CELL_HEIGHT + DROP_GAP;
    assert_eq!(grid[3].pos, [3.0 * cell, 0.0]);
    assert_eq!(grid[4].pos, [0.0, cell]);
    assert_eq!(grid[11].pos, [3.0 * cell, 2.0 * cell]);
}

#[test]
fn a_varied_drop_aligns_on_the_widest_image() {
    let grid = drop_grid([0.0, 0.0], &[1.0, 2.0, 0.5, 1.0]);
    let widest = DROP_CELL_HEIGHT * 2.0;
    assert_eq!(grid[0].size[0], DROP_CELL_HEIGHT);
    assert_eq!(grid[1].pos[0], widest + DROP_GAP);
    assert_eq!(grid[2].pos, [0.0, DROP_CELL_HEIGHT + DROP_GAP]);
    assert_eq!(grid[3].pos[0], widest + DROP_GAP);
}

#[test]
fn a_bad_aspect_is_taken_as_one() {
    let grid = drop_grid([0.0, 0.0], &[f32::NAN, 0.0, -1.0, f32::INFINITY]);
    assert_eq!(grid.len(), 4);
    for placement in &grid {
        assert_eq!(placement.size, [DROP_CELL_HEIGHT, DROP_CELL_HEIGHT]);
    }
}
