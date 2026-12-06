//! The image strip of the Canvases sidebar: the folder menu, the grid of 320
//! thumbnails fitted in square cells, and the drag that feeds the board.

use egui::{
    CornerRadius, CursorIcon, Id, Popup, Pos2, Rect, RichText, ScrollArea, Sense, Ui, Vec2, vec2,
};

use super::ghost::StripDrag;
use super::{CanvasEvent, CanvasView, StripItem};
use crate::{theme, tokens};

/// The gap between two strip cells, in points.
const STRIP_GAP: f32 = 6.0;
/// The least side of a strip cell; the columns follow the strip width.
const MIN_CELL: f32 = 72.0;
/// The height of the folder button, in points.
const FOLDER_BUTTON_HEIGHT: f32 = 30.0;
/// The padding inside the folder button, in points.
const FOLDER_PAD: f32 = 10.0;
/// The room the chevron takes at the right of the folder button, in points.
const CHEVRON_WIDTH: f32 = 16.0;
/// The least room the strip keeps under the canvas list, in points.
pub(super) const STRIP_MIN_HEIGHT: f32 = 160.0;
/// The dash of the outline of a strip cell under a drag, in points.
const DRAG_DASH: f32 = 4.0;
/// The gap between two dashes of that outline, in points.
const DRAG_DASH_GAP: f32 = 3.0;

impl CanvasView {
    /// Draw the image strip: its folder menu and a grid of 320 thumbnails.
    pub(super) fn strip(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("IMAGES")
                .size(tokens::SIZE_CAPTION)
                .color(tokens::TEXT_SECONDARY)
                .strong(),
        );
        ui.add_space(tokens::SPACING_XS);
        self.folder_menu(ui);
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
        // The items are moved out for the draw and put back, so a long strip
        // costs no clone a frame.
        let items = std::mem::take(&mut self.strip);
        theme::scroll_area(
            ui,
            ScrollArea::vertical()
                .id_salt("tarragon-canvas-strip")
                .auto_shrink([false, false]),
            |ui| self.strip_grid(ui, &items),
        );
        self.strip = items;
    }

    /// The full-width button that names the strip folder and opens its menu.
    fn folder_menu(&mut self, ui: &mut Ui) {
        let label = self
            .strip_folder
            .as_deref()
            .and_then(|folder| folder.file_name())
            .map_or_else(
                || "Choose folder".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), FOLDER_BUTTON_HEIGHT),
            Sense::click(),
        );
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
        let fill = if response.hovered() || open {
            tokens::SURFACE_HOVER
        } else {
            tokens::BG_TERTIARY
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(tokens::RADIUS_M), fill);
        let text_right = rect.right() - FOLDER_PAD - CHEVRON_WIDTH;
        crate::sidebar::row::paint_name(
            painter,
            &label,
            rect.left() + FOLDER_PAD,
            text_right,
            rect,
            tokens::TEXT_PRIMARY,
            false,
        );
        paint_chevron(
            painter,
            egui::pos2(
                rect.right() - FOLDER_PAD - CHEVRON_WIDTH / 2.0,
                rect.center().y,
            ),
            tokens::TEXT_SECONDARY,
        );
        let response = response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("The folder the strip shows");
        Popup::menu(&response).show(|ui| {
            ui.set_min_width(rect.width());
            if self.strip_overridden && ui.button("Follow the Gallery").clicked() {
                self.events.push(CanvasEvent::FollowGallery);
                ui.close();
            }
            if ui.button("Choose folder…").clicked() {
                self.events.push(CanvasEvent::PickStripFolder);
                ui.close();
            }
        });
    }

    /// Lay out the strip cells in rows of square cells as many as the width
    /// holds, each thumbnail fitted inside its cell.
    fn strip_grid(&mut self, ui: &mut Ui, items: &[StripItem]) {
        let width = ui.available_width();
        let (columns, cell) = grid_columns(width);
        let rows = items.len().div_ceil(columns);
        #[allow(clippy::cast_precision_loss)]
        let height = rows as f32 * (cell + STRIP_GAP) - STRIP_GAP;
        let (area, _) = ui.allocate_exact_size(vec2(width, height.max(0.0)), Sense::hover());
        for (index, item) in items.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let (column, row) = ((index % columns) as f32, (index / columns) as f32);
            let rect = Rect::from_min_size(
                area.min + vec2(column * (cell + STRIP_GAP), row * (cell + STRIP_GAP)),
                vec2(cell, cell),
            );
            self.strip_cell(ui, item, rect);
        }
    }

    /// Draw one cell: its backdrop, the fitted thumbnail, and its drag.
    fn strip_cell(&mut self, ui: &Ui, item: &StripItem, rect: Rect) {
        let response = ui.interact(
            rect,
            Id::new(("tarragon-canvas-strip-cell", &item.path)),
            Sense::click_and_drag(),
        );
        if ui.is_rect_visible(rect) {
            self.strip_visible.insert(item.path.clone());
        }
        #[cfg(test)]
        self.strip_rects.push(rect);
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            CornerRadius::same(tokens::RADIUS_S),
            tokens::BG_TERTIARY,
        );
        if let Some(texture) = &item.texture {
            let fitted = fit_inside(texture.size_vec2(), rect);
            egui::Image::new((texture.id(), fitted.size()))
                .corner_radius(CornerRadius::same(tokens::RADIUS_XS))
                .paint_at(ui, fitted);
        }
        if response.hovered() {
            painter.rect_stroke(
                rect,
                CornerRadius::same(tokens::RADIUS_S),
                egui::Stroke::new(1.0, tokens::SURFACE_HIGHLIGHT),
                egui::StrokeKind::Inside,
            );
        }
        if response.drag_started()
            && let Some(pointer) = ui.input(|input| input.pointer.press_origin())
        {
            self.fading = None;
            self.dragging = Some(StripDrag::new(
                item.path.clone(),
                item.texture.clone(),
                rect,
                pointer,
            ));
        }
        if response.dragged() {
            drag_outline(painter, rect);
        }
        if let Some(name) = item.path.file_name() {
            let _ = response.on_hover_text(name.to_string_lossy());
        }
    }
}

/// The column count and the cell side for a strip `width` points wide.
pub(super) fn grid_columns(width: f32) -> (usize, f32) {
    // Truncation is the floor here, and the count is at least one.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let columns = (((width + STRIP_GAP) / (MIN_CELL + STRIP_GAP)).floor() as usize).max(1);
    #[allow(clippy::cast_precision_loss)]
    let gaps = (columns - 1) as f32 * STRIP_GAP;
    #[allow(clippy::cast_precision_loss)]
    let cell = ((width - gaps) / columns as f32).max(1.0);
    (columns, cell)
}

/// The largest rect of `size`'s aspect that fits centred in `cell`.
pub(super) fn fit_inside(size: Vec2, cell: Rect) -> Rect {
    if size.x <= 0.0 || size.y <= 0.0 {
        return cell;
    }
    let scale = (cell.width() / size.x).min(cell.height() / size.y);
    Rect::from_center_size(cell.center(), size * scale)
}

/// Paint a small downward chevron centred on `centre`.
fn paint_chevron(painter: &egui::Painter, centre: Pos2, color: egui::Color32) {
    let half = CHEVRON_WIDTH / 4.0;
    let stroke = egui::Stroke::new(1.5, color);
    painter.line_segment(
        [
            centre + vec2(-half, -half / 2.0),
            centre + vec2(0.0, half / 2.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            centre + vec2(0.0, half / 2.0),
            centre + vec2(half, -half / 2.0),
        ],
        stroke,
    );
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
