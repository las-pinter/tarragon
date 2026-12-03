//! Fitting text to its frame: the wrap width of a label, the height a width
//! gives it, double-click editing, and the label size presets.

use egui::{Context, FontId, Ui, Vec2, vec2};
use tarragon_canvas::{Handle, TextSize};

use super::super::{CanvasTextRow, CanvasView, ItemTransform, TextKind, Tool, scene_font};
use crate::tokens;

/// The room a label's wrap width gets past its frame, in scene points, so a
/// label measured on one line never breaks on rounding.
const LABEL_WRAP_SLACK: f32 = 1.0;

/// The width a label with a frame `width` wide wraps at, in scene points.
#[must_use]
pub fn label_wrap(width: f32) -> f32 {
    width + LABEL_WRAP_SLACK
}

/// The size `text` takes at `points`, wrapped at `wrap`, in scene points.
pub(in crate::canvas) fn measured_text(ctx: &Context, text: &str, points: f32, wrap: f32) -> Vec2 {
    let galley = ctx.fonts_mut(|fonts| {
        fonts.layout(
            text.to_owned(),
            FontId::proportional(points),
            tokens::TEXT_PRIMARY,
            wrap,
        )
    });
    galley.size().max(vec2(1.0, points * 1.3))
}

/// Whether a label's frame is narrower than its text on one line, so it
/// wraps.
pub(in crate::canvas) fn is_wrapped(ctx: &Context, row: &CanvasTextRow) -> bool {
    let TextKind::Text(_) = row.kind else {
        return false;
    };
    let one_line = measured_text(ctx, &row.text, scene_font(row.kind), f32::INFINITY);
    row.rect.width() < one_line.x - LABEL_WRAP_SLACK
}

/// The frame a label takes at `width` and `points`, wrapped.
fn label_frame(ctx: &Context, text: &str, points: f32, width: f32) -> Vec2 {
    let height = measured_text(ctx, text, points, label_wrap(width)).y;
    vec2(width, height)
}

impl CanvasView {
    /// Open the editor on the text or note under a double-click of the Select
    /// tool.
    pub(in crate::canvas) fn double_click_edit(&mut self, ui: &Ui, response: &egui::Response) {
        if self.tool != Tool::Select
            || self.crop.is_some()
            || self.editor.is_some()
            || !response.double_clicked_by(egui::PointerButton::Primary)
        {
            return;
        }
        let Some(point) = ui
            .input(|input| input.pointer.interact_pos())
            .and_then(|pos| self.point_to_scene(pos))
        else {
            return;
        };
        let Some(item) = self.item_at(point) else {
            return;
        };
        let Some(row) = self.texts.iter().find(|row| row.item == item).cloned() else {
            return;
        };
        self.open_editor(
            ui.ctx(),
            Some(row.item),
            [row.rect.min.x, row.rect.min.y],
            row.kind,
            row.ink,
        );
        ui.ctx().request_repaint();
    }

    /// Give each label a resize touches the height its new width wraps to,
    /// keeping the corner opposite the dragged `handle` in place. A note keeps
    /// the size the drag gives it.
    pub(in crate::canvas) fn fit_label_resize(
        &self,
        ctx: &Context,
        handle: Handle,
        transforms: &mut [ItemTransform],
    ) {
        for transform in transforms {
            let Some(row) = self.texts.iter().find(|row| row.item == transform.item) else {
                continue;
            };
            let TextKind::Text(_) = row.kind else {
                continue;
            };
            let points = scene_font(row.kind);
            // A frame narrower than one letter wraps every letter.
            let width = transform.size[0].max(points);
            let size = label_frame(ctx, &row.text, points, width);
            let left = matches!(handle, Handle::TopLeft | Handle::BottomLeft);
            let top = matches!(handle, Handle::TopLeft | Handle::TopRight);
            transform.pos = [
                if left {
                    row.rect.max.x - size.x
                } else {
                    row.rect.min.x
                },
                if top {
                    row.rect.max.y - size.y
                } else {
                    row.rect.min.y
                },
            ];
            transform.size = [size.x, size.y];
        }
    }

    /// The frames the selected, unlocked labels take at the preset `size`.
    /// A wrapped label's width scales with the font; any other fits its text
    /// on one line. A locked label keeps its size.
    pub(in crate::canvas) fn preset_frames(
        &self,
        ctx: &Context,
        size: TextSize,
    ) -> Vec<ItemTransform> {
        let points = scene_font(TextKind::Text(size));
        self.texts
            .iter()
            .filter(|row| self.selection.contains(&row.item))
            .filter(|row| matches!(row.kind, TextKind::Text(_)) && !row.locked)
            .map(|row| {
                let frame = if is_wrapped(ctx, row) {
                    // The width grows with the font, so the lines break
                    // where they did.
                    let width = row.rect.width() * points / scene_font(row.kind);
                    label_frame(ctx, &row.text, points, width)
                } else {
                    measured_text(ctx, &row.text, points, f32::INFINITY)
                };
                ItemTransform {
                    item: row.item,
                    pos: [row.rect.min.x, row.rect.min.y],
                    size: [frame.x, frame.y],
                    rotation: 0.0,
                }
            })
            .collect()
    }

    /// The presets of the selection when every selected item is a label,
    /// or none when any other kind is selected or every label is locked.
    pub(in crate::canvas) fn selected_label_presets(&self) -> Option<Vec<TextSize>> {
        let mut presets = Vec::new();
        for pick in self.selected_picks() {
            let super::super::pick::Shape::Text(row) = pick.shape else {
                return None;
            };
            let TextKind::Text(size) = row.kind else {
                return None;
            };
            presets.push(size);
        }
        let any_unlocked = self.selected_picks().iter().any(|pick| !pick.locked);
        (!presets.is_empty() && any_unlocked).then_some(presets)
    }
}
