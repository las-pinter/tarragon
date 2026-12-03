//! The board with no canvas open: a dimmed area and a centred card that
//! offers a new canvas. A strip image dropped on it, or an image link, starts
//! one.

use egui::{Rect, Ui, UiBuilder};

use super::{CanvasEvent, CanvasView, SaveState};
use crate::empty_card::{self, Card, board_icon};
use crate::tokens;

/// The label of the card's button.
pub(super) const NEW_TEXT: &str = "New canvas";

impl CanvasView {
    /// Whether a canvas is open. The app keeps no save state without one.
    pub(super) fn has_canvas(&self) -> bool {
        self.state != SaveState::None
    }

    /// Draw the dimmed board and its card into `area`.
    pub(super) fn empty_board(&mut self, ui: &mut Ui, area: Rect) {
        ui.painter().rect_filled(area, 0.0, tokens::BG_PRIMARY);
        let (big, hint) = if self.rows.is_empty() {
            (
                "No canvases yet",
                "Create a canvas, drag an image from the strip here, or add an image link.",
            )
        } else {
            (
                "No canvas selected",
                "Pick a canvas in the list, or drag an image or add an image link to \
                 start a new one.",
            )
        };
        let card = Card {
            icon: board_icon,
            big,
            hint,
            button: Some(NEW_TEXT),
        };
        let clicked = ui
            .scope_builder(UiBuilder::new().max_rect(area), |ui| {
                empty_card::centred(ui, &card)
            })
            .inner;
        if clicked {
            self.events.push(CanvasEvent::New);
        }
        // A pasted link starts a canvas, as a strip drop does.
        self.paste_key(ui);
    }
}
