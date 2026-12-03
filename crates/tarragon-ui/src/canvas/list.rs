//! The canvas list in the side panel: the header with the New button, one row
//! per canvas, and the row menu (Rename, Duplicate, Delete).

use egui::{
    Align, Button, Color32, CornerRadius, CursorIcon, Id, Layout, Popup, Rect, Response, RichText,
    ScrollArea, Sense, Ui, vec2,
};

use super::manage::CanvasDialog;
use super::strip::STRIP_MIN_HEIGHT;
use super::{CanvasEvent, CanvasRow, CanvasView};
use crate::popup::Rows;
use crate::theme::points;
use crate::tokens;

/// The width of the canvas list, in points.
pub(super) const LIST_WIDTH: f32 = 260.0;
/// The row height of one canvas in the list, in points.
const ROW_HEIGHT: f32 = 34.0;
/// The padding at the left and right edge of a row, in points.
const ROW_PAD: f32 = 8.0;
/// The gap between two rows in the list, in points.
const LIST_ROW_GAP: f32 = 4.0;
/// The width of the row menu button at the right end of a row, in points.
const MENU_BUTTON_WIDTH: f32 = 24.0;
/// The radius of one dot of the row menu button, in points.
const DOT_RADIUS: f32 = 1.6;
/// The gap between the centres of two dots, in points.
const DOT_GAP: f32 = 5.0;

/// The labels of the row menu.
pub(super) const RENAME_TEXT: &str = "Rename...";
pub(super) const DUPLICATE_TEXT: &str = "Duplicate";
pub(super) const DELETE_TEXT: &str = "Delete...";

/// What a row menu asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowAction {
    Rename,
    Duplicate,
    Delete,
}

impl CanvasView {
    /// Draw the canvas list and the image strip.
    pub(super) fn list(&mut self, ui: &mut Ui) {
        let total = ui.available_height();
        let strip_height = (total * 0.5).max(STRIP_MIN_HEIGHT);
        let list_height = (total - strip_height - f32::from(points(tokens::SPACING_M))).max(120.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("CANVASES")
                    .size(tokens::SIZE_CAPTION)
                    .color(tokens::TEXT_SECONDARY)
                    .strong(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let new = ui
                    .add(
                        Button::new(
                            RichText::new("+")
                                .size(tokens::SIZE_TITLE)
                                .color(tokens::CORAL_STRONG),
                        )
                        .frame(false),
                    )
                    .on_hover_text("New canvas");
                if new.clicked() {
                    self.events.push(CanvasEvent::New);
                }
            });
        });
        ui.add_space(tokens::SPACING_S);
        if self.rows.is_empty() {
            ui.label(
                RichText::new("No canvases yet")
                    .size(tokens::SIZE_BODY)
                    .color(tokens::TEXT_SECONDARY),
            );
        } else {
            let rows = self.rows.clone();
            ScrollArea::vertical()
                .id_salt("tarragon-canvas-list")
                .max_height(list_height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = LIST_ROW_GAP;
                    for (index, row) in rows.into_iter().enumerate() {
                        self.list_row(ui, row, index);
                    }
                });
        }
        if let Some(text) = &self.notice {
            ui.add_space(tokens::SPACING_S);
            ui.label(
                RichText::new(text)
                    .size(tokens::SIZE_CAPTION)
                    .color(tokens::CORAL_STRONG),
            );
        }
        ui.add_space(tokens::SPACING_M);
        self.strip(ui);
    }

    /// Draw one row, open its canvas on a click, and act on its menu.
    fn list_row(&mut self, ui: &mut Ui, row: CanvasRow, index: usize) {
        let selected = self.selected.as_deref() == Some(row.path.as_path());
        let (response, action) = draw_row(ui, &row, selected, index);
        match action {
            Some(RowAction::Rename) => self.dialog = Some(CanvasDialog::rename(&row)),
            Some(RowAction::Duplicate) => self.events.push(CanvasEvent::Duplicate(row.path)),
            Some(RowAction::Delete) => self.dialog = Some(CanvasDialog::delete(&row)),
            None if response.clicked() => {
                self.selected = Some(row.path.clone());
                self.events.push(CanvasEvent::Open(row.path));
            }
            None => {}
        }
    }
}

/// Draw one canvas row at the full width. Returns the row's response and the
/// menu choice, from the right-click menu or the menu button.
fn draw_row(
    ui: &mut Ui,
    row: &CanvasRow,
    selected: bool,
    index: usize,
) -> (Response, Option<RowAction>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let response = ui.interact(
        rect,
        Id::new(("tarragon-canvas-row", index)),
        Sense::click(),
    );
    let button_rect = Rect::from_min_max(
        egui::pos2(rect.right() - ROW_PAD - MENU_BUTTON_WIDTH, rect.top()),
        egui::pos2(rect.right() - ROW_PAD / 2.0, rect.bottom()),
    );
    let button = ui.interact(
        button_rect,
        Id::new(("tarragon-canvas-row-menu", index)),
        Sense::click(),
    );
    let mut action = None;
    response.context_menu(|ui| {
        if let Some(chosen) = row_menu(ui, row) {
            action = Some(chosen);
            ui.close();
        }
    });
    let menu_open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button));
    Popup::menu(&button).show(|ui| {
        if let Some(chosen) = row_menu(ui, row) {
            action = Some(chosen);
            ui.close();
        }
    });

    let hovered = response.hovered() || button.hovered();
    let (fill, mut text_color) = crate::sidebar::row::row_colors(selected, hovered);
    if row.missing {
        // A missing canvas keeps the lowest readable text for its fill.
        text_color = if fill == Color32::TRANSPARENT {
            tokens::TEXT_SECONDARY
        } else {
            tokens::TEXT_TERTIARY
        };
    }
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(tokens::RADIUS_M), fill);
    let name = if row.missing {
        format!("{} (missing)", row.name)
    } else {
        row.name.clone()
    };
    // The menu button shows on a hovered or selected row, or while its menu
    // is open, and the name stops short of it.
    let show_button = hovered || selected || menu_open;
    let name_right = if show_button {
        button_rect.left()
    } else {
        rect.right() - ROW_PAD
    };
    crate::sidebar::row::paint_name(
        painter,
        &name,
        rect.left() + ROW_PAD,
        name_right,
        rect,
        text_color,
        selected,
    );
    if show_button {
        let dot_color = if button.hovered() || menu_open {
            tokens::TEXT_PRIMARY
        } else {
            text_color
        };
        let centre = button_rect.center();
        for step in [-1.0, 0.0, 1.0] {
            painter.circle_filled(centre + vec2(step * DOT_GAP, 0.0), DOT_RADIUS, dot_color);
        }
    }
    let button = button.on_hover_text("Canvas actions");
    if button.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    (response.on_hover_cursor(CursorIcon::PointingHand), action)
}

/// The rows of a canvas menu. A missing canvas can only be deleted, which
/// drops it from the list.
fn row_menu(ui: &mut Ui, row: &CanvasRow) -> Option<RowAction> {
    let rows = Rows::new(ui, &[RENAME_TEXT, DUPLICATE_TEXT, DELETE_TEXT], false);
    let mut action = None;
    ui.add_enabled_ui(!row.missing, |ui| {
        if rows.row(ui, RENAME_TEXT, false) {
            action = Some(RowAction::Rename);
        }
        if rows.row(ui, DUPLICATE_TEXT, false) {
            action = Some(RowAction::Duplicate);
        }
    });
    if rows.row(ui, DELETE_TEXT, false) {
        action = Some(RowAction::Delete);
    }
    action
}
