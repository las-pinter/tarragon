//! Moving and resizing an item: its origin, a translation, and a fit to a new
//! box, each keeping every kind's own coordinates in step with its transform.

use crate::model::{Item, ItemKind};

impl Item {
    /// The top-left corner the board places the item by, in scene points.
    ///
    /// A stroke, an arrow, and a line keep their geometry in their own
    /// points, so their corner is the least of those points; every other kind
    /// sits at its transform's position.
    #[must_use]
    pub fn origin(&self) -> [f32; 2] {
        let points: &[[f32; 2]] = match &self.kind {
            ItemKind::Stroke { points, .. } => points,
            ItemKind::Arrow { from, to, .. } | ItemKind::Line { from, to, .. } => {
                return [from[0].min(to[0]), from[1].min(to[1])];
            }
            _ => return self.transform.pos,
        };
        points
            .iter()
            .copied()
            .reduce(|least, point| [least[0].min(point[0]), least[1].min(point[1])])
            .unwrap_or(self.transform.pos)
    }

    /// Slide the item by `delta` scene points: its transform and, for a
    /// stroke, an arrow, or a line, its points.
    pub fn translate(&mut self, delta: [f32; 2]) {
        let shift = |point: &mut [f32; 2]| {
            point[0] += delta[0];
            point[1] += delta[1];
        };
        shift(&mut self.transform.pos);
        match &mut self.kind {
            ItemKind::Stroke { points, .. } => points.iter_mut().for_each(shift),
            ItemKind::Arrow { from, to, .. } | ItemKind::Line { from, to, .. } => {
                shift(from);
                shift(to);
            }
            _ => {}
        }
    }
}

impl Item {
    /// Give the item the box at `pos` with `size`, in scene points. A stroke,
    /// an arrow, or a line scales its points from the box they span to the
    /// new one; an axis the points do not span keeps its offsets.
    pub fn fit_to(&mut self, pos: [f32; 2], size: [f32; 2]) {
        let origin = self.origin();
        let span = self.span(origin);
        let fit = |point: &mut [f32; 2]| *point = fit_point(*point, origin, span, pos, size);
        match &mut self.kind {
            ItemKind::Stroke { points, .. } => points.iter_mut().for_each(fit),
            ItemKind::Arrow { from, to, .. } | ItemKind::Line { from, to, .. } => {
                fit(from);
                fit(to);
            }
            _ => {}
        }
        self.transform.pos = pos;
        self.transform.size = size;
    }

    /// The width and height the item's own points span from `origin`; the
    /// transform's size for any other kind.
    fn span(&self, origin: [f32; 2]) -> [f32; 2] {
        let far = |points: &[[f32; 2]]| {
            points.iter().fold([0.0_f32, 0.0_f32], |far, point| {
                [
                    far[0].max(point[0] - origin[0]),
                    far[1].max(point[1] - origin[1]),
                ]
            })
        };
        match &self.kind {
            ItemKind::Stroke { points, .. } => far(points),
            ItemKind::Arrow { from, to, .. } | ItemKind::Line { from, to, .. } => {
                far(&[*from, *to])
            }
            _ => self.transform.size,
        }
    }
}

/// Map `point` from the box at `origin` spanning `span` into the box at `pos`
/// with `size`, in scene points. An axis the box does not span keeps the
/// point's offset from the origin.
#[must_use]
pub fn fit_point(
    point: [f32; 2],
    origin: [f32; 2],
    span: [f32; 2],
    pos: [f32; 2],
    size: [f32; 2],
) -> [f32; 2] {
    [0, 1].map(|axis| {
        let scale = if span[axis] > f32::EPSILON {
            size[axis] / span[axis]
        } else {
            1.0
        };
        pos[axis] + (point[axis] - origin[axis]) * scale
    })
}

#[cfg(test)]
mod tests {
    use crate::model::{Ink, Item, ItemKind, TextSize, Transform};

    const INK: Ink = Ink {
        rgba: [0, 0, 0, 255],
    };

    fn item(kind: ItemKind) -> Item {
        Item {
            transform: Transform::new([5.0, 6.0], [10.0, 10.0]),
            locked: false,
            kind,
        }
    }

    #[test]
    fn a_path_kind_starts_at_its_least_point() {
        let stroke = item(ItemKind::Stroke {
            ink: INK,
            width: 2.0,
            points: vec![[30.0, 8.0], [12.0, 40.0], [20.0, 20.0]],
        });
        let arrow = item(ItemKind::Arrow {
            ink: INK,
            width: 2.0,
            from: [50.0, 10.0],
            to: [20.0, 30.0],
        });

        assert_eq!(stroke.origin(), [12.0, 8.0]);
        assert_eq!(arrow.origin(), [20.0, 10.0]);
    }

    #[test]
    fn a_boxed_kind_starts_at_its_position() {
        let text = item(ItemKind::Text {
            text: "a".to_owned(),
            size: TextSize::M,
            ink: INK,
        });

        assert_eq!(text.origin(), [5.0, 6.0]);
    }

    #[test]
    fn a_translation_moves_the_points_with_the_transform() {
        let mut line = item(ItemKind::Line {
            ink: INK,
            width: 2.0,
            from: [0.0, 0.0],
            to: [10.0, 4.0],
        });

        line.translate([3.0, -2.0]);

        assert_eq!(line.transform.pos, [8.0, 4.0]);
        let ItemKind::Line { from, to, .. } = line.kind else {
            panic!("the kind stays a line");
        };
        assert_eq!((from, to), ([3.0, -2.0], [13.0, 2.0]));
    }

    #[test]
    fn a_translation_moves_every_stroke_point() {
        let mut stroke = item(ItemKind::Stroke {
            ink: INK,
            width: 2.0,
            points: vec![[0.0, 0.0], [4.0, 4.0]],
        });

        stroke.translate([1.0, 1.0]);

        let ItemKind::Stroke { points, .. } = stroke.kind else {
            panic!("the kind stays a stroke");
        };
        assert_eq!(points, [[1.0, 1.0], [5.0, 5.0]]);
    }

    #[test]
    fn a_fit_scales_stroke_points_into_the_new_box() {
        let mut stroke = item(ItemKind::Stroke {
            ink: INK,
            width: 2.0,
            points: vec![[10.0, 10.0], [30.0, 50.0]],
        });

        stroke.fit_to([0.0, 0.0], [40.0, 20.0]);

        let ItemKind::Stroke { points, .. } = &stroke.kind else {
            panic!("the kind stays a stroke");
        };
        assert_eq!(points, &[[0.0, 0.0], [40.0, 20.0]]);
        assert_eq!(stroke.transform.size, [40.0, 20.0]);
    }

    #[test]
    fn a_flat_stroke_keeps_its_flat_axis() {
        let mut stroke = item(ItemKind::Stroke {
            ink: INK,
            width: 2.0,
            points: vec![[0.0, 5.0], [10.0, 5.0]],
        });

        stroke.fit_to([0.0, 5.0], [20.0, 4.0]);

        let ItemKind::Stroke { points, .. } = &stroke.kind else {
            panic!("the kind stays a stroke");
        };
        assert_eq!(points, &[[0.0, 5.0], [20.0, 5.0]]);
    }

    #[test]
    fn a_fit_sets_a_boxed_kind_transform() {
        let mut rect = item(ItemKind::Rect {
            ink: INK,
            width: 2.0,
        });

        rect.fit_to([1.0, 2.0], [30.0, 40.0]);

        assert_eq!(rect.transform.pos, [1.0, 2.0]);
        assert_eq!(rect.transform.size, [30.0, 40.0]);
    }
}
