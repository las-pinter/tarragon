//! The Canvases sidebar: the list with its New button and row menus on top,
//! a splitter, and the image strip below.

use egui::{
    Align, Button, Color32, CornerRadius, CursorIcon, Id, Layout, Popup, Rect, Response, RichText,
    ScrollArea, Sense, Ui, UiBuilder, vec2,
};

use super::manage::CanvasDialog;
use super::strip::STRIP_MIN_HEIGHT;
use super::{CanvasEvent, CanvasRow, CanvasView};
use crate::popup::Rows;
use crate::{theme, tokens};

/// The width of the sidebar when it opens, in points.
pub(super) const LIST_WIDTH: f32 = 260.0;
/// The narrowest and widest the sidebar drags to, in points.
pub(super) const LIST_WIDTH_RANGE: (f32, f32) = (220.0, 480.0);
/// The share of the sidebar height the canvas list takes when it opens.
pub(super) const LIST_SHARE: f32 = 0.35;
/// The least height of the canvas list part, in points.
const LIST_MIN_HEIGHT: f32 = 72.0;
/// The height of the bar between the list and the strip, in points.
pub(super) const SPLIT_HEIGHT: f32 = 14.0;
/// The size of the grip painted on that bar, in points.
const GRIP_WIDTH: f32 = 32.0;
const GRIP_HEIGHT: f32 = 3.0;
/// The label of the New button.
pub(super) const NEW_TEXT: &str = "+ New";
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
    /// Draw the canvas list, the splitter, and the image strip, stacked.
    pub(super) fn list(&mut self, ui: &mut Ui) {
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
                            RichText::new(NEW_TEXT)
                                .size(tokens::SIZE_BODY)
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
        let rest = ui.available_rect_before_wrap();
        let list_height = self.list_height(rest.height());
        let list_rect = Rect::from_min_size(rest.min, vec2(rest.width(), list_height));
        let split_rect = Rect::from_min_size(
            egui::pos2(rest.left(), list_rect.bottom()),
            vec2(rest.width(), SPLIT_HEIGHT),
        );
        let strip_rect = Rect::from_min_max(egui::pos2(rest.left(), split_rect.bottom()), rest.max);
        ui.scope_builder(UiBuilder::new().max_rect(list_rect), |ui| {
            self.rows_area(ui);
        });
        self.splitter(ui, split_rect, rest.height());
        ui.scope_builder(UiBuilder::new().max_rect(strip_rect), |ui| self.strip(ui));
        ui.advance_cursor_after_rect(rest);
    }

    /// The height of the list part for `total` points of list and strip.
    fn list_height(&self, total: f32) -> f32 {
        let most = (total - SPLIT_HEIGHT - STRIP_MIN_HEIGHT).max(LIST_MIN_HEIGHT);
        (total * self.list_share).clamp(LIST_MIN_HEIGHT.min(most), most)
    }

    /// Draw the rows and the notice line, scrolled inside their part.
    fn rows_area(&mut self, ui: &mut Ui) {
        if self.rows.is_empty() {
            ui.label(
                RichText::new("No canvases yet")
                    .size(tokens::SIZE_BODY)
                    .color(tokens::TEXT_SECONDARY),
            );
        } else {
            let rows = self.rows.clone();
            theme::scroll_area(
                ui,
                ScrollArea::vertical()
                    .id_salt("tarragon-canvas-list")
                    .auto_shrink([false, false])
                    .max_height(ui.available_height() - self.notice_height(ui)),
                |ui| {
                    ui.spacing_mut().item_spacing.y = LIST_ROW_GAP;
                    for (index, row) in rows.into_iter().enumerate() {
                        self.list_row(ui, row, index);
                    }
                },
            );
        }
        if let Some(text) = &self.notice {
            ui.add_space(tokens::SPACING_S);
            ui.label(
                RichText::new(text)
                    .size(tokens::SIZE_CAPTION)
                    .color(tokens::CORAL_STRONG),
            );
        }
    }

    /// The room the notice line takes under the rows, or none.
    fn notice_height(&self, ui: &Ui) -> f32 {
        if self.notice.is_none() {
            return 0.0;
        }
        let font = egui::FontId::proportional(tokens::SIZE_CAPTION);
        ui.fonts_mut(|fonts| fonts.row_height(&font)) + tokens::SPACING_S
    }

    /// The bar between the list and the strip: a drag moves the share of
    /// `total` points the list takes.
    fn splitter(&mut self, ui: &mut Ui, rect: Rect, total: f32) {
        let response = ui
            .interact(rect, Id::new("tarragon-canvas-split"), Sense::drag())
            .on_hover_cursor(CursorIcon::ResizeVertical);
        if response.dragged() && total > 0.0 {
            let height = self.list_height(total) + response.drag_delta().y;
            self.list_share = (height / total).clamp(0.0, 1.0);
        }
        let active = response.hovered() || response.dragged();
        let color = if active {
            tokens::CORAL_STRONG
        } else {
            tokens::SURFACE_HIGHLIGHT
        };
        let grip = Rect::from_center_size(rect.center(), vec2(GRIP_WIDTH, GRIP_HEIGHT));
        ui.painter()
            .rect_filled(grip, CornerRadius::same(tokens::RADIUS_XS), color);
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
