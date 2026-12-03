//! The canvas Rename and Delete dialogs: modal windows over the Canvases
//! workspace, in the look of the Gallery's file dialogs. The link dialog
//! shares their frame and lives in [`super::link`].

use std::path::PathBuf;

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Align2, Button, Context, Event, Id, Key, Label, Modifiers, RichText, TextEdit, vec2};
use tarragon_core::file_name::validate_file_stem;

use super::{CanvasEvent, CanvasRow, CanvasView};
use crate::theme::{dialog_buttons, dialog_frame};
use crate::{backdrop, tokens};

/// Window width, in points.
const WIDTH: f32 = 360.0;
/// The id of the name field.
pub(super) const FIELD_ID: &str = "tarragon-canvas-rename-field";

/// The open dialog of the canvas list.
#[derive(Debug)]
pub(super) enum CanvasDialog {
    /// Ask for a new name.
    Rename {
        /// The canvas file.
        path: PathBuf,
        /// The name when the dialog opened.
        name: String,
        /// The text of the field.
        text: String,
        /// Set until the field has focus and its text is selected.
        fresh: bool,
    },
    /// Ask before the canvas file goes to the Trash.
    Delete {
        /// The canvas file.
        path: PathBuf,
        /// The canvas name.
        name: String,
        /// Whether the file is already gone, so only the list entry goes.
        missing: bool,
        /// Set until the default button has focus.
        fresh: bool,
    },
    /// Ask for an image link.
    Link {
        /// The text of the field.
        text: String,
        /// The scene point the link goes to, or none for the visible centre.
        at: Option<[f32; 2]>,
        /// Set until the field has focus and its text is selected.
        fresh: bool,
    },
}

/// What one frame of a dialog decided.
pub(super) enum Step {
    /// The dialog stays open.
    Stay,
    /// The dialog closes with no event.
    Close,
    /// The dialog closes and sends this event.
    Send(CanvasEvent),
}

impl CanvasDialog {
    /// The Rename dialog for `row`, with its name in the field.
    pub(super) fn rename(row: &CanvasRow) -> Self {
        Self::Rename {
            path: row.path.clone(),
            name: row.name.clone(),
            text: row.name.clone(),
            fresh: true,
        }
    }

    /// The Delete dialog for `row`.
    pub(super) fn delete(row: &CanvasRow) -> Self {
        Self::Delete {
            path: row.path.clone(),
            name: row.name.clone(),
            missing: row.missing,
            fresh: true,
        }
    }
}

impl CanvasView {
    /// Draw the open dialog, if any, and queue its event when it confirms.
    pub(super) fn show_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        backdrop::show(ctx, "tarragon-canvas-dialog-backdrop");
        // Consumed here, so the board never sees the same Escape.
        let step = if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            Step::Close
        } else {
            match &mut dialog {
                CanvasDialog::Rename {
                    path,
                    name,
                    text,
                    fresh,
                } => {
                    let rows = &self.rows;
                    show_rename(ctx, path, name, text, fresh, rows)
                }
                CanvasDialog::Delete {
                    path,
                    name,
                    missing,
                    fresh,
                } => show_delete(ctx, path, name, *missing, fresh),
                CanvasDialog::Link { text, at, fresh } => {
                    super::link::show_link(ctx, text, *at, fresh)
                }
            }
        };
        match step {
            Step::Stay => self.dialog = Some(dialog),
            Step::Close => {}
            Step::Send(event) => self.events.push(event),
        }
    }

    /// Whether a canvas dialog is open.
    #[cfg(test)]
    pub(crate) fn dialog_open(&self) -> bool {
        self.dialog.is_some()
    }
}

/// Judge a typed name: `Ok(None)` when unchanged, `Ok(Some)` when valid.
fn verdict(
    path: &std::path::Path,
    name: &str,
    text: &str,
    rows: &[CanvasRow],
) -> Result<Option<String>, String> {
    if text == name {
        return Ok(None);
    }
    let extension = path
        .extension()
        .map(|ext| ext.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder = path.parent();
    let taken = |whole: &str| {
        rows.iter().any(|row| {
            row.path != path
                && row.path.parent() == folder
                && row.path.file_name().is_some_and(|other| other == whole)
        })
    };
    validate_file_stem(text, &extension, taken)
        .map(|()| Some(text.to_owned()))
        .map_err(|error| error.to_string())
}

/// Draw the Rename dialog.
fn show_rename(
    ctx: &Context,
    path: &std::path::Path,
    name: &str,
    text: &mut String,
    fresh: &mut bool,
    rows: &[CanvasRow],
) -> Step {
    let mut step = Step::Stay;
    egui::Window::new("Rename canvas")
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .frame(dialog_frame())
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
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
                    .desired_width(ui.available_width()),
            );
            let judged = verdict(path, name, text, rows);
            if let Err(reason) = &judged {
                ui.label(
                    RichText::new(reason)
                        .size(tokens::SIZE_SMALL)
                        .color(tokens::TAG_ERROR_TEXT),
                );
            }
            let ok = judged.is_ok();
            let enter = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if enter && !ok {
                response.request_focus();
            }
            let (mut clicked_ok, mut cancel) = (false, false);
            dialog_buttons(ui, |ui| {
                clicked_ok = ui.add_enabled(ok, Button::new("OK")).clicked();
                cancel = ui.button("Cancel").clicked();
            });
            if cancel {
                step = Step::Close;
            } else if clicked_ok || (enter && ok) {
                step = match judged {
                    Ok(Some(name)) => Step::Send(CanvasEvent::Rename {
                        path: path.to_path_buf(),
                        name,
                    }),
                    _ => Step::Close,
                };
            }
        });
    step
}

/// Draw the Delete dialog. "Move to Trash" is the default button.
fn show_delete(
    ctx: &Context,
    path: &std::path::Path,
    name: &str,
    missing: bool,
    fresh: &mut bool,
) -> Step {
    // Only a new press counts, and nothing before the default button has
    // focus, so the Enter that confirmed a menu choice cannot confirm here.
    if take_enter(ctx) && !*fresh {
        return Step::Send(CanvasEvent::Delete(path.to_path_buf()));
    }
    let mut step = Step::Stay;
    let question = if missing {
        format!("Remove '{name}' from the list? Its file is already gone.")
    } else {
        format!("Move '{name}' to the Trash? The images on it are not touched.")
    };
    let confirm_text = if missing { "Remove" } else { "Move to Trash" };
    egui::Window::new("Delete canvas")
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .frame(dialog_frame())
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.add(Label::new(question).wrap());
            ui.add_space(tokens::SPACING_S);
            dialog_buttons(ui, |ui| {
                let confirm = ui.add(Button::new(confirm_text));
                let cancel = ui.button("Cancel");
                if *fresh {
                    // A button keeps focus only from a frame that drew it.
                    if ui.memory(|memory| memory.has_focus(confirm.id)) {
                        *fresh = false;
                    } else {
                        confirm.request_focus();
                    }
                }
                if cancel.clicked() {
                    step = Step::Close;
                } else if confirm.clicked() {
                    step = Step::Send(CanvasEvent::Delete(path.to_path_buf()));
                }
            });
        });
    step
}

/// Take every Enter key event out of the input, so a focused button never
/// sees one. Returns whether one of them was a new press.
fn take_enter(ctx: &Context) -> bool {
    ctx.input_mut(|input| {
        let mut pressed = false;
        input.events.retain(|event| match event {
            Event::Key {
                key: Key::Enter,
                pressed: down,
                repeat,
                ..
            } => {
                pressed |= *down && !*repeat;
                false
            }
            _ => true,
        });
        pressed
    })
}

/// Select all of `text` in the field `id`.
pub(super) fn select_all(ctx: &Context, id: Id, text: &str) {
    let mut state = TextEditState::default();
    let end = CCursor::new(text.chars().count());
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(0), end)));
    state.store(ctx, id);
}
