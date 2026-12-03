//! Canvas drawings: the rows the board paints, and the edits the app records.

use eframe::egui::{Rect, pos2, vec2};
use tarragon_canvas::{Item, ItemKind, Transform};
use tarragon_ui::canvas::{CanvasDrawingRow, DrawingKind, ink_color};

use super::App;

impl App {
    /// Hand the board the drawings it paints.
    pub(super) fn publish_canvas_drawings(&mut self) {
        let Some(open) = &self.canvas else {
            self.shell.canvas_mut().set_drawings(Vec::new());
            return;
        };
        let mut rows = Vec::new();
        for (index, item) in open.document.canvas().items.iter().enumerate() {
            let kind = match &item.kind {
                ItemKind::Stroke { ink, width, points } => DrawingKind::Stroke {
                    ink: ink_color(*ink),
                    width: *width,
                    points: points.clone(),
                },
                ItemKind::Arrow {
                    ink,
                    width,
                    from,
                    to,
                } => DrawingKind::Arrow {
                    ink: ink_color(*ink),
                    width: *width,
                    from: *from,
                    to: *to,
                },
                ItemKind::Line {
                    ink,
                    width,
                    from,
                    to,
                } => DrawingKind::Line {
                    ink: ink_color(*ink),
                    width: *width,
                    from: *from,
                    to: *to,
                },
                ItemKind::Rect { ink, width } => {
                    let [x, y] = item.transform.pos;
                    let [w, h] = item.transform.size;
                    DrawingKind::Rect {
                        ink: ink_color(*ink),
                        width: *width,
                        rect: Rect::from_min_size(pos2(x, y), vec2(w, h)),
                    }
                }
                _ => continue,
            };
            rows.push(CanvasDrawingRow {
                item: index,
                kind,
                locked: item.locked,
            });
        }
        self.shell.canvas_mut().set_drawings(rows);
    }

    /// Store one drawing as one undo step.
    ///
    /// The kind's own coordinates are the geometry; the transform records
    /// their bounds for a later selection pass.
    pub(super) fn apply_drawing(&mut self, at: [f32; 2], size: [f32; 2], kind: ItemKind) {
        if !matches!(
            kind,
            ItemKind::Stroke { .. }
                | ItemKind::Arrow { .. }
                | ItemKind::Line { .. }
                | ItemKind::Rect { .. }
        ) {
            return;
        }
        let Some(open) = &mut self.canvas else {
            return;
        };
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new(at, size),
                locked: false,
                kind,
            });
        });
        self.mark_canvas_edit();
    }

    /// Remove one drawing as one undo step; other kinds are never removed.
    pub(super) fn erase_drawing(&mut self, item: usize) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let removable = open
            .document
            .canvas()
            .items
            .get(item)
            .is_some_and(|target| {
                matches!(
                    target.kind,
                    ItemKind::Stroke { .. }
                        | ItemKind::Arrow { .. }
                        | ItemKind::Line { .. }
                        | ItemKind::Rect { .. }
                )
            });
        if !removable {
            return;
        }
        open.document.edit(|canvas| {
            canvas.items.remove(item);
        });
        // The removal renumbers the items, so no index selection stays.
        self.canvas_selection.clear();
        self.mark_canvas_edit();
    }

    /// Move the ends of the arrow or line at `item`, as one undo step. A
    /// locked item, another kind, and ends that did not move change nothing.
    pub(super) fn set_ends(&mut self, item: usize, from: [f32; 2], to: [f32; 2]) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let Some(target) = open.document.canvas().items.get(item) else {
            return;
        };
        let (ItemKind::Arrow {
            from: old_from,
            to: old_to,
            ..
        }
        | ItemKind::Line {
            from: old_from,
            to: old_to,
            ..
        }) = &target.kind
        else {
            return;
        };
        let same =
            |a: [f32; 2], b: [f32; 2]| !super::differs(a[0], b[0]) && !super::differs(a[1], b[1]);
        if target.locked || (same(*old_from, from) && same(*old_to, to)) {
            return;
        }
        open.document.edit(|canvas| {
            let Some(target) = canvas.items.get_mut(item) else {
                return;
            };
            if let ItemKind::Arrow {
                from: old_from,
                to: old_to,
                ..
            }
            | ItemKind::Line {
                from: old_from,
                to: old_to,
                ..
            } = &mut target.kind
            {
                *old_from = from;
                *old_to = to;
            }
            // The transform records the box the ends span.
            target.transform.pos = [from[0].min(to[0]), from[1].min(to[1])];
            target.transform.size = [(to[0] - from[0]).abs(), (to[1] - from[1]).abs()];
        });
        self.mark_canvas_edit();
    }
}
