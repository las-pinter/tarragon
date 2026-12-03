//! Moving an item: its origin and a translation that keeps every kind's own
//! coordinates in step with its transform.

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
}
