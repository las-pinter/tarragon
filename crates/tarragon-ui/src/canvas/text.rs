//! Text items and sticky notes: the tool bar, the painting of both kinds, and
//! the in-place editor.
//!
//! A text item paints inside the scene layer, so the zoom scales it with the
//! images. The editor is a screen-space field at the item's rect, with the
//! font scaled by the zoom. A commit reports one [`CanvasEvent::SetText`]; the
//! app records it as one undo step.

use egui::{
    Area, Color32, Context, CornerRadius, FontId, Id, Key, Margin, Modifiers, Order, Pos2, Rect,
    Stroke, Ui, Vec2, vec2,
};
use tarragon_canvas::TextSize;

use super::{CanvasEvent, CanvasView};
use crate::tokens;

pub(in crate::canvas) mod fit;
mod paint;
mod tools;

pub(super) use paint::paint_text;

/// The active board tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Select and transform items.
    #[default]
    Select,
    /// Pan the board with a primary drag.
    Pan,
    /// Place or edit text items.
    Text,
    /// Place or edit sticky notes.
    Sticky,
    /// Draw pen strokes.
    Pen,
    /// Draw an arrow.
    Arrow,
    /// Draw a plain line.
    Line,
    /// Draw a rectangle.
    Rect,
    /// Remove drawings under the pointer.
    Eraser,
}

/// The kind of text an item paints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    /// A text label, in one of the four size presets.
    Text(TextSize),
    /// A sticky note.
    Sticky,
}

/// One text item or note the board paints, in scene points.
#[derive(Clone)]
pub struct CanvasTextRow {
    /// The index of the item in the document.
    pub item: usize,
    /// The frame before rotation.
    pub rect: Rect,
    /// The text.
    pub text: String,
    /// The label size or the note kind.
    pub kind: TextKind,
    /// The text colour.
    pub ink: Color32,
    /// Whether the item is locked (it ignores moves).
    pub locked: bool,
}

/// The note text size, in scene points.
pub const STICKY_POINTS: f32 = 14.0;
/// The padding inside a note, in scene points.
pub const STICKY_PAD: f32 = 12.0;
/// The corner radius of a note, in scene points.
pub const STICKY_RADIUS: u8 = 6;
/// The alpha of a note's tinted background.
pub const STICKY_TINT_ALPHA: u8 = 40;
/// The width of a new label's editor, in scene points.
const EDITOR_WIDTH: f32 = 240.0;
/// The frame margin and border around the editor field, in points.
const EDITOR_INSET: f32 = 5.0;
/// The four ink colours of the design page.
pub(super) const INKS: [Color32; 4] = [
    tokens::CORAL_BRIGHT,
    tokens::AMBER_ACCENT,
    tokens::TEXT_PRIMARY,
    tokens::BUCKET_BLUE,
];

/// The in-place editor of one text item.
pub(super) struct TextEditor {
    /// The item under edit, or none for a new one.
    pub(super) item: Option<usize>,
    /// The top-left corner in scene points.
    at: [f32; 2],
    /// The size preset of a label, or the note kind.
    kind: TextKind,
    /// The ink colour.
    ink: Color32,
    /// The text while it is typed.
    buffer: String,
    /// The frame an edit keeps: a note's size, or a wrapped label's width.
    size: Option<Vec2>,
}

impl CanvasView {
    /// The active tool, for a test.
    #[cfg(test)]
    pub(super) fn tool(&self) -> Tool {
        self.tool
    }

    /// The open editor, for a test.
    #[cfg(test)]
    pub(super) fn editing(&self) -> Option<(Option<usize>, &str)> {
        self.editor
            .as_ref()
            .map(|editor| (editor.item, editor.buffer.as_str()))
    }

    /// Set the text while the editor is open, for a test.
    #[cfg(test)]
    pub(super) fn type_text(&mut self, text: &str) {
        if let Some(editor) = &mut self.editor {
            editor.buffer = text.to_owned();
        }
    }

    /// Read the tool keys. A focused field keeps its keys.
    pub(super) fn tool_keys(&mut self, ui: &Ui) {
        if self.keys_blocked || ui.ctx().text_edit_focused() || self.editor.is_some() {
            return;
        }
        let next = if press(ui, Key::V) {
            Some(Tool::Select)
        } else if press(ui, Key::H) {
            Some(Tool::Pan)
        } else if press(ui, Key::T) {
            Some(Tool::Text)
        } else if press(ui, Key::N) {
            Some(Tool::Sticky)
        } else if press(ui, Key::P) {
            Some(Tool::Pen)
        } else if press(ui, Key::A) {
            Some(Tool::Arrow)
        } else if press(ui, Key::L) {
            Some(Tool::Line)
        } else if press(ui, Key::R) {
            Some(Tool::Rect)
        } else if press(ui, Key::E) {
            Some(Tool::Eraser)
        } else {
            None
        };
        if let Some(tool) = next {
            self.tool = tool;
            self.drawing = None;
            if tool != Tool::Select {
                self.leave_crop();
            }
        }
    }

    /// A press on the board with a text tool opens an editor on the item under
    /// the pointer, or on a new item at the press.
    pub(super) fn text_tool_input(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        was_editing: bool,
    ) {
        if !matches!(self.tool, Tool::Text | Tool::Sticky)
            || self.crop.is_some()
            || was_editing
            // Space+drag pans; it never opens an editor.
            || ui.input(|input| input.key_down(Key::Space))
        {
            // The press that closed an editor this frame places nothing; the
            // next press does. A press inside the field is the field's.
            return;
        }
        let Some(point) = ui
            .input(|input| input.pointer.interact_pos())
            .and_then(|pos| self.point_to_scene(pos))
        else {
            return;
        };
        if !ui.input(|input| input.pointer.primary_pressed()) || !response.hovered() {
            return;
        }
        // An existing text item under the pointer edits in place.
        if let Some(row) = self
            .texts
            .iter()
            .rev()
            .find(|row| row.rect.contains(Pos2::new(point[0], point[1])))
        {
            let (item, at, kind, ink) = (
                row.item,
                [row.rect.min.x, row.rect.min.y],
                row.kind,
                row.ink,
            );
            self.open_editor(ui.ctx(), Some(item), at, kind, ink);
            return;
        }
        let kind = match self.tool {
            Tool::Sticky => TextKind::Sticky,
            _ => TextKind::Text(self.text_preset),
        };
        self.open_editor(ui.ctx(), None, point, kind, self.ink);
        ui.ctx().request_repaint();
    }

    /// Open the editor on `item`, or on a new item at `at`. An existing note
    /// keeps its size, and a wrapped label its width.
    pub(super) fn open_editor(
        &mut self,
        ctx: &Context,
        item: Option<usize>,
        at: [f32; 2],
        kind: TextKind,
        ink: Color32,
    ) {
        let row = item.and_then(|item| self.texts.iter().find(|row| row.item == item));
        let buffer = row.map(|row| row.text.clone()).unwrap_or_default();
        let size = row
            .filter(|row| row.kind == TextKind::Sticky || fit::is_wrapped(ctx, row))
            .map(|row| row.rect.size());
        self.editor = Some(TextEditor {
            item,
            at,
            kind,
            ink,
            buffer,
            size,
        });
        self.gesture = None;
        self.end_drag = None;
        self.preview.clear();
        self.drag_select = None;
    }

    /// Draw the bottom tool bar and the choices of the active tool.
    pub(super) fn tools(&mut self, ui: &mut Ui, area: Rect) {
        const BAR_HEIGHT: f32 = 36.0;
        let at = Pos2::new(area.center().x, area.bottom() - 12.0);
        if let Some(tool) = tools::tool_bar(ui, at, self.tool) {
            self.tool = tool;
            self.drawing = None;
            self.commit_open_editor(ui.ctx());
            if tool != Tool::Select {
                self.leave_crop();
            }
        }
        if matches!(self.tool, Tool::Select | Tool::Pan | Tool::Eraser) {
            return;
        }
        let at = Pos2::new(at.x, at.y - BAR_HEIGHT - 8.0);
        if matches!(self.tool, Tool::Text | Tool::Sticky) {
            let (ink, preset) =
                tools::text_choices(ui, at, self.tool, self.editor_size(), self.editor_ink());
            if let Some(size) = preset {
                self.text_preset = size;
                if let Some(editor) = &mut self.editor
                    && matches!(editor.kind, TextKind::Text(_))
                {
                    editor.kind = TextKind::Text(size);
                }
            }
            if let Some(colour) = ink {
                self.ink = colour;
                if let Some(editor) = &mut self.editor {
                    editor.ink = colour;
                }
            }
            return;
        }
        let (ink, width) = tools::draw_choices(ui, at, self.editor_ink(), self.stroke_width);
        if let Some(colour) = ink {
            self.ink = colour;
        }
        if let Some(width) = width {
            self.stroke_width = width;
        }
    }

    /// The preset an open text editor shows.
    fn editor_size(&self) -> TextSize {
        self.editor
            .as_ref()
            .and_then(|editor| match editor.kind {
                TextKind::Text(size) => Some(size),
                TextKind::Sticky => None,
            })
            .unwrap_or(self.text_preset)
    }

    /// The ink an open editor shows.
    fn editor_ink(&self) -> Color32 {
        self.editor.as_ref().map_or(self.ink, |editor| editor.ink)
    }

    /// Draw the in-place editor and commit it when the user leaves it.
    pub(super) fn text_editor(&mut self, ui: &mut Ui, response: &egui::Response) {
        let Some(editor) = &self.editor else { return };
        let at = editor.at;
        let kind = editor.kind;
        let ink = editor.ink;
        let multi = kind == TextKind::Sticky;
        let width = match (kind, editor.size) {
            (_, Some(size)) => size.x,
            (TextKind::Sticky, None) => Self::sticky_scene_size().x,
            (TextKind::Text(_), None) => EDITOR_WIDTH,
        };
        // The frame's margin and border sit around the field, so the field's
        // text starts where the item's text does.
        let top_left = self.scene_to_screen(at) - vec2(EDITOR_INSET, EDITOR_INSET);
        let screen_width = width * self.zoom;
        let font = FontId::proportional(scene_font(kind) * self.zoom);
        let mut action = None;
        let area = Area::new(Id::new("tarragon-canvas-text-editor"))
            .order(Order::Foreground)
            .fixed_pos(top_left)
            .show(ui.ctx(), |ui| {
                let Some(editor) = &mut self.editor else {
                    return;
                };
                egui::Frame::new()
                    .fill(tokens::BG_SECONDARY)
                    .corner_radius(CornerRadius::same(tokens::RADIUS_S))
                    .stroke(Stroke::new(1.0, tokens::CORAL_BRIGHT))
                    .inner_margin(Margin::same(4))
                    .show(ui, |ui| {
                        // The editor's own keys are taken first, so the field
                        // never turns Enter into a newline for a label. A
                        // window over the board keeps its keys.
                        if !self.keys_blocked {
                            ui.input_mut(|input| {
                                if input.consume_key(Modifiers::NONE, Key::Escape) {
                                    action = Some(Action::Cancel);
                                } else if (!multi && input.consume_key(Modifiers::NONE, Key::Enter))
                                    || input.consume_key(Modifiers::COMMAND, Key::Enter)
                                {
                                    action = Some(Action::Commit);
                                }
                            });
                        }
                        if action.is_some() {
                            return;
                        }
                        let field = if multi {
                            egui::TextEdit::multiline(&mut editor.buffer)
                        } else {
                            egui::TextEdit::singleline(&mut editor.buffer)
                        };
                        let response = ui.add(
                            field
                                .font(font.clone())
                                .text_color(ink)
                                .desired_width(screen_width),
                        );
                        if self.keys_blocked {
                            // A window over the board keeps the keyboard.
                            response.surrender_focus();
                        } else {
                            // A swatch or another control can take the
                            // keyboard; the field takes it back while the
                            // editor is open.
                            response.request_focus();
                        }
                    });
            });
        if action.is_none()
            && response.hovered()
            && ui.input(|input| input.pointer.primary_pressed())
            && let Some(pos) = ui.input(|input| input.pointer.interact_pos())
            && !area.response.rect.contains(pos)
        {
            // A board press outside the field commits.
            action = Some(Action::Commit);
        }
        match action {
            Some(Action::Commit) => self.commit_open_editor(ui.ctx()),
            Some(Action::Cancel) => self.cancel_editor(ui),
            None => {}
        }
    }

    /// Commit the open editor, if any, as one [`CanvasEvent::SetText`] and
    /// close it.
    ///
    /// This needs no board frame, so a canvas replaced outside the board can
    /// commit the typed text before the switch.
    pub fn commit_open_editor(&mut self, ctx: &Context) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        let text = editor.buffer.trim().to_owned();
        if text.is_empty() {
            // An emptied item is removed; a new empty one adds nothing.
            if let Some(item) = editor.item {
                self.events.push(CanvasEvent::SetText {
                    item: Some(item),
                    at: editor.at,
                    size: [1.0, 1.0],
                    kind: editor.kind,
                    ink: editor.ink.to_srgba_unmultiplied(),
                    text,
                });
            }
            ctx.request_repaint();
            return;
        }
        let (kind, size) = match editor.kind {
            TextKind::Text(preset) => {
                let points = scene_font(editor.kind);
                let size = match editor.size {
                    // A wrapped label keeps its width and grows downwards.
                    Some(frame) => vec2(
                        frame.x,
                        fit::measured_text(ctx, &text, points, fit::label_wrap(frame.x)).y,
                    ),
                    None => fit::measured_text(ctx, &text, points, f32::INFINITY),
                };
                (TextKind::Text(preset), size)
            }
            TextKind::Sticky => {
                let size = editor.size.unwrap_or_else(Self::sticky_scene_size);
                (TextKind::Sticky, size)
            }
        };
        self.events.push(CanvasEvent::SetText {
            item: editor.item,
            at: editor.at,
            size: [size.x, size.y],
            kind,
            ink: editor.ink.to_srgba_unmultiplied(),
            text,
        });
        ctx.request_repaint();
    }

    /// Close the editor and change nothing.
    fn cancel_editor(&mut self, ui: &Ui) {
        self.editor = None;
        ui.ctx().request_repaint();
    }

    /// The scene size of a note.
    fn sticky_scene_size() -> Vec2 {
        vec2(220.0, 150.0)
    }
}

/// The font size of a text kind, in scene points.
#[must_use]
pub fn scene_font(kind: TextKind) -> f32 {
    match kind {
        TextKind::Text(TextSize::S) => 16.0,
        TextKind::Text(TextSize::M) => 24.0,
        TextKind::Text(TextSize::L) => 36.0,
        TextKind::Text(TextSize::Xl) => 56.0,
        TextKind::Sticky => STICKY_POINTS,
    }
}

/// Whether the user pressed `key` this frame without modifiers.
fn press(ui: &Ui, key: Key) -> bool {
    ui.input_mut(|input| input.consume_key(Modifiers::NONE, key))
}

/// The action an editor frame asks for.
#[derive(Clone, Copy)]
enum Action {
    /// Store the text.
    Commit,
    /// Leave the text as it was.
    Cancel,
}
