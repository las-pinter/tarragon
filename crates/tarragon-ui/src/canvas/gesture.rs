//! The move, resize, and rotate gestures.
//!
//! A gesture keeps the item transforms it started from and the scene point it
//! began at. Each frame it derives the transforms the pointer yields, so the
//! board can paint a live preview; on release the same derivation is the one
//! undo step the app applies.

use tarragon_canvas::{Handle, Transform, snap_rotation};

use super::ItemTransform;

/// How near the gesture's start the pointer must be to count as no movement,
/// in scene points.
const ANCHOR_EPSILON: f32 = 0.01;

/// What a gesture does to its items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Slide every item by the pointer delta.
    Move,
    /// Resize one item by the dragged corner.
    Resize(Handle),
    /// Turn one item about its centre.
    Rotate,
}

/// A gesture in progress.
#[derive(Clone, Debug)]
pub(super) struct Gesture {
    kind: Kind,
    /// The starting transform of each item the gesture changes.
    items: Vec<ItemTransform>,
    /// The scene point the gesture began at.
    anchor: [f32; 2],
    /// The angle from the item centre to the anchor, for a rotation.
    start_angle: f32,
}

impl Gesture {
    /// A move of `items` that began at `anchor`, in scene points.
    pub(super) fn moving(items: Vec<ItemTransform>, anchor: [f32; 2]) -> Self {
        Self {
            kind: Kind::Move,
            items,
            anchor,
            start_angle: 0.0,
        }
    }

    /// A resize of `item` by `handle` that began at `anchor`.
    pub(super) fn resizing(item: ItemTransform, handle: Handle, anchor: [f32; 2]) -> Self {
        Self {
            kind: Kind::Resize(handle),
            items: vec![item],
            anchor,
            start_angle: 0.0,
        }
    }

    /// A rotation of `item` that began at `anchor`.
    pub(super) fn rotating(item: ItemTransform, anchor: [f32; 2]) -> Self {
        let start_angle = angle_from(&item, anchor);
        Self {
            kind: Kind::Rotate,
            items: vec![item],
            anchor,
            start_angle,
        }
    }

    /// The corner a resize drags, or none for a move or a rotation.
    pub(super) fn handle(&self) -> Option<Handle> {
        match self.kind {
            Kind::Resize(handle) => Some(handle),
            Kind::Move | Kind::Rotate => None,
        }
    }

    /// The transforms the gesture yields at `point`, in scene points. With
    /// `snap`, a rotation rounds to 15 degrees and a resize keeps the aspect.
    pub(super) fn transforms(&self, point: [f32; 2], snap: bool) -> Vec<ItemTransform> {
        self.items
            .iter()
            .map(|start| self.one(start, point, snap))
            .collect()
    }

    /// The transforms that differ from where the gesture started. A pointer
    /// still within [`ANCHOR_EPSILON`] of the start counts as no movement: a
    /// resize recomputes its frame and can drift at a zero delta.
    #[expect(
        clippy::float_cmp,
        reason = "a move past the anchor epsilon reports the values it produced"
    )]
    pub(super) fn changed(&self, point: [f32; 2], snap: bool) -> Vec<ItemTransform> {
        if distance(point, self.anchor) <= ANCHOR_EPSILON {
            return Vec::new();
        }
        self.items
            .iter()
            .filter_map(|start| {
                let next = self.one(start, point, snap);
                (next.pos != start.pos
                    || next.size != start.size
                    || next.rotation != start.rotation)
                    .then_some(next)
            })
            .collect()
    }

    /// The transform one starting item yields at `point`.
    fn one(&self, start: &ItemTransform, point: [f32; 2], snap: bool) -> ItemTransform {
        match self.kind {
            Kind::Move => ItemTransform {
                pos: [
                    start.pos[0] + (point[0] - self.anchor[0]),
                    start.pos[1] + (point[1] - self.anchor[1]),
                ],
                ..*start
            },
            Kind::Resize(handle) => {
                let delta = [point[0] - self.anchor[0], point[1] - self.anchor[1]];
                let resized = model(start).resize(handle, delta, snap);
                ItemTransform {
                    pos: resized.pos,
                    size: resized.size,
                    ..*start
                }
            }
            Kind::Rotate => {
                let delta = wrap_angle(angle_from(start, point) - self.start_angle);
                let turned = start.rotation + delta;
                let rotation = if snap { snap_rotation(turned) } else { turned };
                ItemTransform { rotation, ..*start }
            }
        }
    }
}

/// The angle from the item centre to `point`, in radians.
fn angle_from(item: &ItemTransform, point: [f32; 2]) -> f32 {
    let centre = [
        item.pos[0] + item.size[0] / 2.0,
        item.pos[1] + item.size[1] / 2.0,
    ];
    (point[1] - centre[1]).atan2(point[0] - centre[0])
}

/// A model transform for the item's position, size, and rotation.
fn model(item: &ItemTransform) -> Transform {
    Transform {
        pos: item.pos,
        size: item.size,
        rotation: item.rotation,
        flip_h: false,
        flip_v: false,
        crop: None,
    }
}

/// The distance between two scene points.
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Wrap `angle` into `(-PI, PI]`, so a rotation across the branch cut adds no
/// extra turn.
fn wrap_angle(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let mut angle = angle % TAU;
    if angle > PI {
        angle -= TAU;
    } else if angle <= -PI {
        angle += TAU;
    }
    angle
}
