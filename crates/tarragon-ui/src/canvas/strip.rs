//! The image strip of the Canvases sidebar: the folder menu, the grid of 320
//! thumbnails, and the drag that feeds the board.

use egui::{Align, CornerRadius, Layout, Rect, RichText, ScrollArea, Sense, Ui, vec2};

use super::{CanvasEvent, CanvasView};
use crate::tokens;

/// The gap between two strip cells, in points.
const STRIP_GAP: f32 = 6.0;
/// The strip shows this many cells per row.
const STRIP_COLUMNS: f32 = 3.0;
/// The least room the strip keeps under the canvas list, in points.
pub(super) const STRIP_MIN_HEIGHT: f32 = 160.0;
/// The dash of the outline of a strip cell under a drag, in points.
const DRAG_DASH: f32 = 4.0;
/// The gap between two dashes of that outline, in points.
const DRAG_DASH_GAP: f32 = 3.0;

impl CanvasView {
    /// Draw the image strip: its folder menu and a grid of 320 thumbnails.
    pub(super) fn strip(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("IMAGES")
                    .size(tokens::SIZE_CAPTION)
                    .color(tokens::TEXT_SECONDARY)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = self
                    .strip_folder
                    .as_deref()
                    .and_then(|folder| folder.file_name())
                    .map_or_else(
                        || "Choose folder".to_owned(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                ui.menu_button(
                    RichText::new(label)
                        .size(tokens::SIZE_CAPTION)
                        .color(tokens::TEXT_SECONDARY),
                    |ui| {
                        if self.strip_overridden && ui.button("Follow the Gallery").clicked() {
                            self.events.push(CanvasEvent::FollowGallery);
                            ui.close();
                        }
                        if ui.button("Choose folder…").clicked() {
                            self.events.push(CanvasEvent::PickStripFolder);
                            ui.close();
                        }
                    },
                );
            });
        });
        ui.add_space(tokens::SPACING_S);
        self.strip_visible.clear();
        #[cfg(test)]
        self.strip_rects.clear();
        if self.strip.is_empty() {
            ui.label(
                RichText::new("No images")
                    .size(tokens::SIZE_BODY)
                    .color(tokens::TEXT_SECONDARY),
            );
            return;
        }
        let width = ui.available_width();
        let cell = ((width - (STRIP_COLUMNS - 1.0) * STRIP_GAP) / STRIP_COLUMNS).max(24.0);
        // The items are moved out for the draw and put back, so a long strip
        // costs no clone a frame.
        let items = std::mem::take(&mut self.strip);
        ScrollArea::vertical()
            .id_salt("tarragon-canvas-strip")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(STRIP_GAP, STRIP_GAP);
                ui.horizontal_wrapped(|ui| {
                    for item in &items {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(cell, cell), Sense::click_and_drag());
                        if ui.is_rect_visible(rect) {
                            self.strip_visible.insert(item.path.clone());
                        }
                        #[cfg(test)]
                        self.strip_rects.push(rect);
                        if let Some(texture) = &item.texture {
                            egui::Image::new((texture.id(), rect.size()))
                                .corner_radius(CornerRadius::same(tokens::RADIUS_S))
                                .paint_at(ui, rect);
                        } else {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(tokens::RADIUS_S),
                                tokens::BG_TERTIARY,
                            );
                        }
                        if response.drag_started() {
                            self.dragging = Some(item.path.clone());
                        }
                        if response.dragged() {
                            drag_outline(ui.painter(), rect);
                        }
                        if let Some(name) = item.path.file_name() {
                            let _ = response.on_hover_text(name.to_string_lossy());
                        }
                    }
                });
            });
        self.strip = items;
    }
}

/// Paint the dashed coral outline of a strip cell under a drag.
fn drag_outline(painter: &egui::Painter, rect: Rect) {
    let stroke = egui::Stroke::new(2.0, tokens::CORAL_STRONG);
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    for pair in corners.windows(2) {
        painter.extend(egui::Shape::dashed_line(
            pair,
            stroke,
            DRAG_DASH,
            DRAG_DASH_GAP,
        ));
    }
}
