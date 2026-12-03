//! The painting of text items and sticky notes.

use egui::{Color32, CornerRadius, FontId, Ui, vec2};

use super::{
    CanvasTextRow, STICKY_PAD, STICKY_POINTS, STICKY_RADIUS, STICKY_TINT_ALPHA, TextKind,
    scene_font,
};

/// Paint one text item or note inside the scene layer. The item under edit
/// hides its painted copy, so the editor alone shows it.
pub(in crate::canvas) fn paint_text(ui: &Ui, row: &CanvasTextRow, editing: Option<usize>) {
    if Some(row.item) == editing {
        return;
    }
    let painter = ui.painter();
    match row.kind {
        TextKind::Text(_) => {
            let font = FontId::proportional(scene_font(row.kind));
            // A label wraps at its frame; a label measured on one line fits.
            let galley = painter.layout(
                row.text.clone(),
                font,
                row.ink,
                super::fit::label_wrap(row.rect.width()),
            );
            painter.galley(row.rect.min, galley, row.ink);
        }
        TextKind::Sticky => {
            let background = Color32::from_rgba_unmultiplied(
                row.ink.r(),
                row.ink.g(),
                row.ink.b(),
                STICKY_TINT_ALPHA,
            );
            painter.rect_filled(row.rect, CornerRadius::same(STICKY_RADIUS), background);
            let wrap = (row.rect.width() - 2.0 * STICKY_PAD).max(1.0);
            let font = FontId::proportional(STICKY_POINTS);
            let galley = painter.layout(row.text.clone(), font, row.ink, wrap);
            // A note keeps its text inside the tinted box.
            painter.with_clip_rect(row.rect).galley(
                row.rect.min + vec2(STICKY_PAD, STICKY_PAD),
                galley,
                row.ink,
            );
        }
    }
}
