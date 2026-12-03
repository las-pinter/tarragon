//! Canvas text items and sticky notes: the rows the board paints, and the
//! edit the app records.

use eframe::egui::{Rect, pos2, vec2};
use tarragon_canvas::{Ink, Item, ItemKind, TextSize, Transform};
use tarragon_ui::canvas::{CanvasTextRow, ItemTransform, TextKind, ink_color};

use super::App;

impl App {
    /// Hand the board the text items and notes it paints.
    pub(super) fn publish_canvas_texts(&mut self) {
        let Some(open) = &self.canvas else {
            self.shell.canvas_mut().set_texts(Vec::new());
            return;
        };
        let mut rows = Vec::new();
        for (index, item) in open.document.canvas().items.iter().enumerate() {
            let (kind, text, ink) = match &item.kind {
                ItemKind::Text { text, size, ink } => (TextKind::Text(*size), text, ink),
                ItemKind::Sticky { text, ink } => (TextKind::Sticky, text, ink),
                _ => continue,
            };
            let [pos_x, pos_y] = item.transform.pos;
            let [width, height] = item.transform.size;
            rows.push(CanvasTextRow {
                item: index,
                rect: Rect::from_min_size(pos2(pos_x, pos_y), vec2(width, height)),
                text: text.clone(),
                kind,
                ink: ink_color(*ink),
                locked: item.locked,
            });
        }
        self.shell.canvas_mut().set_texts(rows);
    }

    /// Store one text edit as one undo step. `item` is none for a new item.
    pub(super) fn apply_text(
        &mut self,
        item: Option<usize>,
        at: [f32; 2],
        size: [f32; 2],
        kind: TextKind,
        ink: [u8; 4],
        text: String,
    ) {
        if text.trim().is_empty() {
            // An emptied item is removed; an empty new item changes nothing.
            let Some(index) = item else {
                return;
            };
            let Some(open) = &mut self.canvas else {
                return;
            };
            let removable = open
                .document
                .canvas()
                .items
                .get(index)
                .is_some_and(|target| {
                    matches!(target.kind, ItemKind::Text { .. } | ItemKind::Sticky { .. })
                });
            if !removable {
                return;
            }
            open.document.edit(|canvas| {
                canvas.items.remove(index);
            });
            // The removal renumbers the items, so no index selection stays.
            self.canvas_selection.clear();
            self.mark_canvas_edit();
            return;
        }
        let Some(open) = &mut self.canvas else {
            return;
        };
        let ink = Ink { rgba: ink };
        let kind = match kind {
            TextKind::Text(preset) => ItemKind::Text {
                text: text.clone(),
                size: preset,
                ink,
            },
            TextKind::Sticky => ItemKind::Sticky { text, ink },
        };
        if let Some(index) = item {
            let Some(target) = open.document.canvas().items.get(index) else {
                return;
            };
            if !matches!(target.kind, ItemKind::Text { .. } | ItemKind::Sticky { .. }) {
                // A stale index never turns another kind into text.
                return;
            }
            let unchanged = target.kind == kind
                && !super::differs(target.transform.size[0], size[0])
                && !super::differs(target.transform.size[1], size[1]);
            if unchanged {
                return;
            }
            open.document.edit(|canvas| {
                if let Some(target) = canvas.items.get_mut(index) {
                    target.kind = kind;
                    target.transform.size = size;
                }
            });
        } else {
            let item = Item {
                transform: Transform::new(at, size),
                locked: false,
                kind,
            };
            open.document.edit(|canvas| canvas.items.push(item));
        }
        self.mark_canvas_edit();
    }

    /// Set the size preset of the labels among `frames` and give each its
    /// new frame, as one undo step. A locked label and any other kind are
    /// left alone.
    pub(super) fn apply_text_size(&mut self, size: TextSize, frames: &[ItemTransform]) {
        let Some(open) = &mut self.canvas else {
            return;
        };
        let items = &open.document.canvas().items;
        let labels: Vec<&ItemTransform> = frames
            .iter()
            .filter(|frame| {
                items
                    .get(frame.item)
                    .is_some_and(|item| !item.locked && matches!(item.kind, ItemKind::Text { .. }))
            })
            .collect();
        if labels.is_empty() {
            return;
        }
        open.document.edit(|canvas| {
            for frame in &labels {
                if let Some(item) = canvas.items.get_mut(frame.item)
                    && let ItemKind::Text { size: preset, .. } = &mut item.kind
                {
                    *preset = size;
                    item.transform.pos = frame.pos;
                    item.transform.size = frame.size;
                }
            }
        });
        self.mark_canvas_edit();
    }
}
