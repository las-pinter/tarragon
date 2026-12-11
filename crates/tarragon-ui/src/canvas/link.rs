//! The image link entry points: the link dialog, the board's right-click
//! menu (which also selects every item), and the paste key.

use egui::containers::SetOpenCommand;
use egui::{
    Align2, Button, Context, Id, Key, Label, Popup, Pos2, Response, RichText, TextEdit, Ui, vec2,
};
use tarragon_canvas::image_url;

use super::manage::{CanvasDialog, Step, select_all};
use super::{CanvasEvent, CanvasView};
use crate::theme::{dialog_buttons, dialog_frame};
use crate::tokens;

/// Window width, in points.
const WIDTH: f32 = 420.0;
/// The id of the link field.
pub(super) const FIELD_ID: &str = "tarragon-canvas-link-field";
/// The label of the board menu row that opens the link dialog.
pub(super) const ADD_LINK_TEXT: &str = "Add image link...";
/// The label of the board menu row that pastes a link.
pub(super) const PASTE_TEXT: &str = "Paste";
/// The label of the board menu row that selects every item.
pub(super) const SELECT_ALL_TEXT: &str = "Select all";
/// The line under a field that holds no link.
pub(super) const NOT_A_LINK: &str = "Enter an https link to an image.";
/// The line under a field that holds a plain http link.
pub(super) const PLAIN_HTTP: &str =
    "Plain http links are not supported. Use the https form of the link.";

/// The reason a field's text is no link, or none when it is empty.
fn refusal(text: &str) -> Option<&'static str> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let plain_http = text
        .as_bytes()
        .get(..7)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"http://"));
    Some(if plain_http { PLAIN_HTTP } else { NOT_A_LINK })
}

impl CanvasView {
    /// Open the link dialog with `prefill` in its field. The link goes to the
    /// scene point `at`, or to the visible centre.
    pub fn open_link_dialog(&mut self, prefill: String, at: Option<[f32; 2]>) {
        self.dialog = Some(CanvasDialog::Link {
            text: prefill,
            at,
            fresh: true,
        });
    }

    /// Ask the app for the link dialog, so it can prefill it from the
    /// clipboard.
    pub fn ask_link(&mut self, at: Option<[f32; 2]>) {
        self.events.push(CanvasEvent::AskLink { at });
    }

    /// Queue a paste when this frame carries one and the pointer rests on the
    /// board. Reading the clipboard changes nothing by itself, and an open
    /// editor keeps its text until the app answers.
    pub(super) fn paste_key(&mut self, ui: &Ui) {
        if self.keys_blocked || ui.ctx().text_edit_focused() || !took_paste(ui) {
            return;
        }
        let pointer = ui.input(|input| input.pointer.latest_pos());
        if let Some(at) = pointer.and_then(|pos| self.point_to_scene(pos)) {
            self.events.push(CanvasEvent::PasteLink { at: Some(at) });
        }
    }

    /// Open the board menu on a right-click that lands on no item; the menu's
    /// rows act at the clicked scene point.
    pub(super) fn board_menu(&mut self, ui: &Ui, response: &Response) {
        let id = Id::new("tarragon-canvas-board-menu");
        let mut command = None;
        if response.secondary_clicked() {
            // The scene's response reports scene points, so the screen
            // point comes from the input.
            let screen = ui.input(|input| input.pointer.interact_pos());
            let at = screen.and_then(|pos| self.point_to_scene(pos));
            if let (Some(screen), Some(at)) = (screen, at)
                && self.item_at(at).is_none()
            {
                ui.data_mut(|data| data.insert_temp(id, (screen, at)));
                command = Some(SetOpenCommand::Bool(true));
            }
        } else if response.clicked() {
            command = Some(SetOpenCommand::Bool(false));
        }
        let Some((screen, at)) = ui.data(|data| data.get_temp::<(Pos2, [f32; 2])>(id)) else {
            return;
        };
        let every = self.every_item();
        let mut chosen = None;
        Popup::menu(response)
            .open_memory(command)
            .at_position(screen)
            .show(|ui| {
                if ui.button(PASTE_TEXT).clicked() {
                    chosen = Some(CanvasEvent::PasteLink { at: Some(at) });
                } else if ui.button(ADD_LINK_TEXT).clicked() {
                    chosen = Some(CanvasEvent::AskLink { at: Some(at) });
                } else if ui
                    .add_enabled(!every.is_empty(), egui::Button::new(SELECT_ALL_TEXT))
                    .clicked()
                {
                    chosen = Some(CanvasEvent::SelectRect(every.clone()));
                }
                if chosen.is_some() {
                    ui.close();
                }
            });
        if let Some(event) = chosen {
            self.events.push(event);
        }
    }
}

/// Whether this frame carries a paste event.
///
/// The windowing layer turns Ctrl+V into [`egui::Event::Paste`] and sends no
/// key event for the V, so the shortcut reads the paste instead.
fn took_paste(ui: &Ui) -> bool {
    ui.input(|input| {
        input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::Paste(_)))
    })
}

/// Draw the link dialog. "Add" is enabled once the field holds a link.
pub(super) fn show_link(
    ctx: &Context,
    text: &mut String,
    at: Option<[f32; 2]>,
    fresh: &mut bool,
) -> Step {
    let mut step = Step::Stay;
    egui::Window::new("Add image link")
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .frame(dialog_frame())
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.add(Label::new("The image downloads once and stays on this computer.").wrap());
            ui.add_space(tokens::SPACING_S);
            let id = Id::new(FIELD_ID);
            if *fresh {
                // The field keeps a selection only while it has focus, so the
                // selection waits for a frame that starts with focus.
                if ui.memory(|memory| memory.has_focus(id)) {
                    select_all(ui.ctx(), id, text);
                    *fresh = false;
                } else {
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
            }
            let response = ui.add(
                TextEdit::singleline(text)
                    .id(id)
                    .hint_text("https://")
                    .desired_width(ui.available_width()),
            );
            let url = image_url(text).map(str::to_owned);
            if let Some(reason) = url.is_none().then(|| refusal(text)).flatten() {
                ui.label(
                    RichText::new(reason)
                        .size(tokens::SIZE_SMALL)
                        .color(tokens::TAG_ERROR_TEXT),
                );
            }
            let enter = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if enter && url.is_none() {
                response.request_focus();
            }
            let (mut add, mut cancel) = (false, false);
            dialog_buttons(ui, |ui| {
                add = ui.add_enabled(url.is_some(), Button::new("Add")).clicked();
                cancel = ui.button("Cancel").clicked();
            });
            if cancel {
                step = Step::Close;
            } else if (add || enter)
                && let Some(url) = url
            {
                step = Step::Send(CanvasEvent::AddLink { url, at });
            }
        });
    step
}
