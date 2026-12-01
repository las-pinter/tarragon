//! The selection toolbar and the selection keyboard shortcuts.

use egui::{
    Align2, Area, Button, CornerRadius, Frame, Id, Key, Margin, Modifiers, Order, Pos2, Rect,
    RichText, Ui,
};

use super::{CanvasEvent, CanvasView, SelectionAction};
use crate::theme::points;
use crate::tokens;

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

/// Whether the pointer rests on the board, so a paste belongs to it.
fn pointer_on_board(ui: &Ui, board: Rect) -> bool {
    ui.input(|input| {
        input
            .pointer
            .latest_pos()
            .is_some_and(|pos| board.contains(pos))
    })
}

/// Take one fresh press of `key` held with exactly `modifiers`.
///
/// A held key repeats, and a destructive shortcut must act once, so a repeat
/// is neither taken nor counted. The modifiers come from the event itself: the
/// input state can still be empty in the frame that carries the press.
fn take_press(ui: &Ui, key: Key, modifiers: Modifiers) -> bool {
    ui.input_mut(|input| {
        let fresh = input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: pressed,
                    modifiers: held,
                    pressed: true,
                    repeat: false,
                    ..
                } if *pressed == key && held.matches_exact(modifiers)
            )
        });
        fresh && input.consume_key(modifiers, key)
    })
}

/// The gap between the selection and its toolbar, in points. It clears the
/// rotate handle, which sits 28 points above the frame.
const TOOLBAR_GAP: f32 = 44.0;
/// The rough height of the toolbar, in points, to place it above the frame.
const TOOLBAR_HEIGHT: f32 = 32.0;
/// One toolbar button and what it asks for.
#[derive(Clone, Copy)]
enum Toolbar {
    /// An action the app applies to the selection.
    Action(SelectionAction),
    /// Crop mode, which the view runs itself.
    Crop,
}

/// The toolbar's buttons and the action each raises.
const BUTTONS: [(&str, Toolbar); 6] = [
    ("Front", Toolbar::Action(SelectionAction::BringFront)),
    ("Back", Toolbar::Action(SelectionAction::SendBack)),
    ("Flip H", Toolbar::Action(SelectionAction::FlipH)),
    ("Flip V", Toolbar::Action(SelectionAction::FlipV)),
    ("Crop", Toolbar::Crop),
    ("Lock", Toolbar::Action(SelectionAction::ToggleLock)),
];

impl CanvasView {
    /// Queue an event that changes the document. Crop mode names an item by
    /// index, and a mutation can renumber the items, so the mode leaves first.
    fn push_change(&mut self, event: CanvasEvent) {
        self.leave_crop();
        // The editor names an item by index, which a mutation can renumber.
        self.editor = None;
        self.events.push(event);
    }

    /// Read the selection shortcuts and draw the selection toolbar.
    pub(super) fn actions(&mut self, ui: &mut Ui, area: Rect) {
        self.shortcuts(ui);
        self.toolbar(ui, area);
    }

    /// Read the selection keyboard shortcuts. Undo and redo work with an empty
    /// selection; the rest need one.
    ///
    /// The modifiers come from each key event, not from the input state: under
    /// X11 the state can still be empty in the frame that carries the press.
    fn shortcuts(&mut self, ui: &Ui) {
        // A focused text field keeps its own keys, and a window over the board
        // owns the keyboard; either way the board acts on none of them.
        if self.keys_blocked || ui.ctx().text_edit_focused() {
            return;
        }
        if take_press(ui, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT) {
            self.push_change(CanvasEvent::Redo);
        } else if take_press(ui, Key::Z, Modifiers::COMMAND) {
            self.push_change(CanvasEvent::Undo);
        }
        if took_paste(ui) && pointer_on_board(ui, self.board_area) {
            // Reading the clipboard changes nothing by itself, and an open
            // editor keeps its text until the app answers.
            self.events.push(CanvasEvent::PasteLink);
        }
        if self.selection.is_empty() {
            return;
        }
        if take_press(ui, Key::Delete, Modifiers::NONE)
            || take_press(ui, Key::Backspace, Modifiers::NONE)
        {
            self.push_change(CanvasEvent::Action(SelectionAction::Delete));
        }
        if take_press(ui, Key::D, Modifiers::COMMAND) {
            self.push_change(CanvasEvent::Action(SelectionAction::Duplicate));
        }
        if take_press(ui, Key::OpenBracket, Modifiers::NONE) {
            self.push_change(CanvasEvent::Action(SelectionAction::SendBack));
        }
        if take_press(ui, Key::CloseBracket, Modifiers::NONE) {
            self.push_change(CanvasEvent::Action(SelectionAction::BringFront));
        }
    }

    /// Draw the toolbar above the selection.
    fn toolbar(&mut self, ui: &mut Ui, area: Rect) {
        if self.selection.is_empty() {
            return;
        }
        if self.crop.is_some() {
            // Crop mode shows only the crop chrome; a document action leaves
            // the mode, and Enter or a click outside leaves it too.
            return;
        }
        let Some(bounds) = self.selection_screen_bounds() else {
            return;
        };
        let x = bounds
            .center()
            .x
            .clamp(area.left() + 8.0, area.right() - 8.0);
        let y = (bounds.top() - TOOLBAR_GAP - TOOLBAR_HEIGHT).max(area.top() + 4.0);
        let mut chosen = None;
        // Crop mode needs one image; a group has no single crop window.
        let crop_item = self.single_unlocked().map(|row| row.item);
        Area::new(Id::new("tarragon-canvas-toolbar"))
            .order(Order::Foreground)
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(Pos2::new(x, y))
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(tokens::BG_TERTIARY)
                    .corner_radius(CornerRadius::same(tokens::RADIUS_M))
                    .inner_margin(Margin::symmetric(points(tokens::SPACING_XS), 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (label, action) in BUTTONS {
                                if matches!(action, Toolbar::Crop) && crop_item.is_none() {
                                    continue;
                                }
                                let button =
                                    Button::new(RichText::new(label).size(tokens::SIZE_CAPTION));
                                if ui.add(button.frame(false)).clicked() {
                                    chosen = Some(action);
                                }
                            }
                        });
                    });
            });
        if chosen.is_some() {
            // A toolbar action changes the document; the editor's text goes
            // first so it is not silently dropped.
            self.commit_open_editor(ui.ctx());
        }
        if let Some(Toolbar::Crop) = chosen
            && let Some(item) = crop_item
        {
            self.enter_crop(item);
            ui.ctx().request_repaint();
        } else if let Some(Toolbar::Action(action)) = chosen {
            self.push_change(CanvasEvent::Action(action));
            ui.ctx().request_repaint();
        }
    }

    /// The screen rect around the selected items, from their painted frames.
    fn selection_screen_bounds(&self) -> Option<Rect> {
        let mut bounds: Option<Rect> = None;
        for row in &self.images {
            if !self.selection.contains(&row.item) {
                continue;
            }
            let (rect, rotation) = self.frame_of(row);
            for corner in super::selection::corners_of(rect, rotation) {
                let point = self.scene_to_screen(corner);
                let dot = Rect::from_center_size(point, egui::Vec2::ZERO);
                bounds = Some(bounds.map_or(dot, |bounds| bounds.union(dot)));
            }
        }
        bounds
    }
}
