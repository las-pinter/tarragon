//! The empty card: a dashed icon, a big line, a hint, and an optional button,
//! centred in the space an empty view leaves.

mod icon;

use egui::{Align, Label, RichText, Ui, UiBuilder};

pub(crate) use self::icon::{board_icon, folder_icon};
use crate::tokens;
use crate::widgets::action_button;

/// The width at which the hint wraps.
const HINT_WIDTH: f32 = 440.0;
/// The size of the big line.
const BIG_SIZE: f32 = 15.0;

/// What one empty card says.
pub(crate) struct Card<'a> {
    /// Draws the icon above the text.
    pub(crate) icon: fn(&mut Ui),
    /// The big line.
    pub(crate) big: &'a str,
    /// The hint under it.
    pub(crate) hint: &'a str,
    /// The button label, if the card has one.
    pub(crate) button: Option<&'a str>,
}

/// The height `card` takes, measured in an invisible pass.
pub(crate) fn height(ui: &mut Ui, card: &Card<'_>) -> f32 {
    // A child ui is used because a scope would move the parent cursor down.
    let mut probe = ui.new_child(
        UiBuilder::new()
            .max_rect(ui.available_rect_before_wrap())
            .sizing_pass()
            .invisible(),
    );
    column(&mut probe, card);
    probe.min_rect().height()
}

/// Draw `card` centred in the space left in `ui`. Returns whether its button
/// was clicked.
pub(crate) fn centred(ui: &mut Ui, card: &Card<'_>) -> bool {
    let area = ui.available_size();
    let height = height(ui, card);
    ui.allocate_ui(area, |ui| {
        ui.add_space(((area.y - height) / 2.0).max(0.0));
        column(ui, card)
    })
    .inner
}

/// Draw the centred column. Returns whether the button was clicked.
pub(crate) fn column(ui: &mut Ui, card: &Card<'_>) -> bool {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = tokens::SPACING_M;
        (card.icon)(ui);
        // The labels are not selectable, so a click on the text reaches a
        // sensor under it.
        ui.add(
            Label::new(
                RichText::new(card.big)
                    .size(BIG_SIZE)
                    .color(tokens::TEXT_SECONDARY),
            )
            .selectable(false),
        );
        ui.scope(|ui| {
            ui.set_max_width(HINT_WIDTH.min(ui.available_width()));
            ui.add(
                Label::new(
                    RichText::new(card.hint)
                        .size(tokens::SIZE_CAPTION)
                        .color(tokens::TEXT_SECONDARY),
                )
                .halign(Align::Center)
                .selectable(false),
            );
        });
        card.button
            .is_some_and(|label| action_button(ui, label).clicked())
    })
    .inner
}
