//! The Canvases buttons of the top bar: "+ Link" and "Export PNG".

use egui::{RichText, Ui, Vec2};

use super::{CanvasExportScale, MenuEvent, style_menu_button};
use crate::tokens;

/// The room the two buttons need together, in points, without the gaps.
pub(super) const WIDTH: f32 = EXPORT_BUTTON_WIDTH + LINK_BUTTON_WIDTH;
/// The room the export button needs, in points.
const EXPORT_BUTTON_WIDTH: f32 = 96.0;
/// The room the link button needs, in points.
const LINK_BUTTON_WIDTH: f32 = 64.0;
/// The label of the link button.
pub(super) const LINK_TEXT: &str = "+ Link";
/// The padding of the export button, in points: the page's 12-point side
/// padding, and the vertical padding that centres the label in its height.
const EXPORT_BUTTON_PAD: Vec2 = Vec2::new(12.0, 7.0);
/// The height of the export button, in points, as the design page draws it.
pub(super) const EXPORT_BUTTON_HEIGHT: f32 = 32.0;

/// The Canvases "Export PNG" button and its three scale choices.
///
/// The button takes the raised fill, the 32-point height, and the side padding
/// the design page draws, and the same open look and meeting rows as the
/// menus.
pub(super) fn export_menu(ui: &mut Ui, events: &mut Vec<MenuEvent>) {
    ui.scope(|ui| {
        style_menu_button(
            ui,
            (tokens::SURFACE_HOVER, tokens::TEXT_PRIMARY),
            (tokens::SURFACE_HIGHLIGHT, tokens::TEXT_PRIMARY),
            Some(tokens::RADIUS_L),
        );
        ui.spacing_mut().button_padding = EXPORT_BUTTON_PAD;
        ui.spacing_mut().interact_size.y = EXPORT_BUTTON_HEIGHT;
        ui.menu_button(RichText::new("Export PNG").size(tokens::SIZE_BODY), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (label, scale) in [
                ("1×", CanvasExportScale::One),
                ("2×", CanvasExportScale::Two),
                ("4×", CanvasExportScale::Four),
            ] {
                if ui.button(label).clicked() {
                    events.push(MenuEvent::ExportCanvas(scale));
                    ui.close();
                }
            }
        });
    });
}

/// Draw the Canvases "+ Link" button in the look of the export button.
/// Returns whether it was clicked.
pub(super) fn link_button(ui: &mut Ui) -> bool {
    ui.scope(|ui| {
        style_menu_button(
            ui,
            (tokens::SURFACE_HOVER, tokens::TEXT_PRIMARY),
            (tokens::SURFACE_HIGHLIGHT, tokens::TEXT_PRIMARY),
            Some(tokens::RADIUS_L),
        );
        ui.spacing_mut().button_padding = EXPORT_BUTTON_PAD;
        ui.spacing_mut().interact_size.y = EXPORT_BUTTON_HEIGHT;
        ui.button(RichText::new(LINK_TEXT).size(tokens::SIZE_BODY))
            .on_hover_text("Add an image from a web link")
            .clicked()
    })
    .inner
}
