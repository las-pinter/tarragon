//! The Canvases workspace: the canvas list and the image strip on the left,
//! and the board.
//!
//! The board is an infinite `Scene` from 5 % to 800 %, with a dot grid, a
//! minimap of the visible part, and a zoom bar.

use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;

use egui::{
    Align, Button, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Pos2, Rect,
    Response, RichText, ScrollArea, Sense, Ui, vec2,
};

use tarragon_canvas::{Crop, Ink};

use self::board::BOARD_SIZE;
use self::strip::STRIP_MIN_HEIGHT;
use crate::theme::{panel_frame, points};
use crate::tokens;

pub(super) mod actions;
pub(super) mod board;
pub(super) mod crop;
pub(super) mod draw;
pub(super) mod geometry;
pub(super) mod gesture;
pub(super) mod overlays;
pub(super) mod selection;
pub(super) mod strip;
pub(super) mod text;

pub use draw::{ARROW_HEAD_TURN, CanvasDrawingRow, DrawingKind, head_length};
pub use geometry::turned_bounds;
pub use text::{
    CanvasTextRow, STICKY_PAD, STICKY_POINTS, STICKY_RADIUS, STICKY_TINT_ALPHA, TextKind, Tool,
    scene_font,
};

/// The view colour of a stored ink.
#[must_use]
pub fn ink_color(ink: Ink) -> Color32 {
    let [red, green, blue, alpha] = ink.rgba;
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// The width of the canvas list, in points.
const LIST_WIDTH: f32 = 260.0;
/// The row height of one canvas in the list, in points.
const ROW_HEIGHT: f32 = 34.0;
/// The padding at the left and right edge of a row, in points.
const ROW_PAD: f32 = 8.0;
/// The gap between two rows in the list, in points.
const LIST_ROW_GAP: f32 = 4.0;

/// One canvas the side panel lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanvasRow {
    /// The canvas file.
    pub path: PathBuf,
    /// The canvas name.
    pub name: String,
    /// Whether the file is gone.
    pub missing: bool,
}

impl CanvasRow {
    /// A row for the canvas at `path`.
    #[must_use]
    pub fn new(path: PathBuf, name: String, missing: bool) -> Self {
        Self {
            path,
            name,
            missing,
        }
    }
}

/// What the top bar says about the open canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SaveState {
    /// No canvas is open.
    #[default]
    None,
    /// The file holds the latest change.
    Saved,
    /// A change has not reached the file.
    Unsaved,
    /// A write is running.
    Saving,
}

impl SaveState {
    /// The text of the mark, or none when no canvas is open.
    #[must_use]
    pub fn label(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Saved => Some("Saved"),
            Self::Unsaved => Some("Unsaved"),
            Self::Saving => Some("Saving"),
        }
    }
}

/// A choice the Canvas workspace reports to the app.
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasEvent {
    /// The user asked for a new canvas.
    New,
    /// The user asked to open the canvas at this path.
    Open(PathBuf),
    /// The user asked for the strip's folder.
    PickStripFolder,
    /// The user asked the strip to follow the Gallery's folder again.
    FollowGallery,
    /// The user asked to relink the missing item at this document index.
    Relink(usize),
    /// The user asked to download the failed URL image at this index again.
    Retry(usize),
    /// The user pressed Ctrl+V on the board; the app reads the clipboard.
    PasteLink,
    /// Images were dropped on the board at a scene point.
    DropImages {
        /// The dropped source files.
        paths: Vec<PathBuf>,
        /// The scene point under the pointer.
        at: [f32; 2],
    },
    /// The user clicked an item; with `additive`, the rest of the selection
    /// stays.
    Select {
        /// The document index of the item.
        item: usize,
        /// Whether the click adds to the selection.
        additive: bool,
    },
    /// The user clicked the empty board.
    ClearSelection,
    /// A selection rectangle finished; carries the covered document indices.
    SelectRect(Vec<usize>),
    /// A crop drag finished on this item.
    Crop {
        /// The document index of the item.
        item: usize,
        /// The crop window in fractions of the item's frame.
        crop: Crop,
    },
    /// A move, resize, or rotate gesture finished; carries each item's new
    /// position, size, and rotation.
    TransformItems(Vec<ItemTransform>),
    /// A drawing tool finished a stroke or a shape; the app stores it.
    AddDrawing {
        /// The drawing.
        kind: tarragon_canvas::ItemKind,
        /// The item's top-left corner in scene points.
        at: [f32; 2],
        /// The item's size in scene points.
        size: [f32; 2],
    },
    /// The eraser removed the drawing at this document index.
    Erase {
        /// The document index of the item.
        item: usize,
    },
    /// The selection toolbar or a shortcut asked for an action.
    Action(SelectionAction),
    /// A text edit finished. `item` is none for a new text item.
    SetText {
        /// The edited item, or none for a new one.
        item: Option<usize>,
        /// The top-left corner in scene points.
        at: [f32; 2],
        /// The item's size in scene points.
        size: [f32; 2],
        /// The label size, or the note kind.
        kind: TextKind,
        /// The text colour, as sRGB bytes.
        ink: [u8; 4],
        /// The text.
        text: String,
    },
    /// Undo one step.
    Undo,
    /// Redo one step.
    Redo,
}

/// An action the selection toolbar or a shortcut applies to the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionAction {
    /// Move the selected items to the top of the z order.
    BringFront,
    /// Move the selected items to the bottom of the z order.
    SendBack,
    /// Flip the selected items left to right.
    FlipH,
    /// Flip the selected items top to bottom.
    FlipV,
    /// Lock or unlock the selected items together.
    ToggleLock,
    /// Remove the selected items.
    Delete,
    /// Copy the selected items with a small offset and select the copies.
    Duplicate,
}

/// The position, size, and rotation a gesture sets on one item.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemTransform {
    /// The document index of the item.
    pub item: usize,
    /// The top-left corner before rotation, in scene points.
    pub pos: [f32; 2],
    /// The unrotated size, in scene points.
    pub size: [f32; 2],
    /// Clockwise rotation in radians about the centre.
    pub rotation: f32,
}

impl ItemTransform {
    /// The frame a preview paints: its rect and its rotation.
    #[must_use]
    pub fn frame(&self) -> (Rect, f32) {
        (
            Rect::from_min_size(
                Pos2::new(self.pos[0], self.pos[1]),
                egui::Vec2::new(self.size[0], self.size[1]),
            ),
            self.rotation,
        )
    }
}

/// One image in the strip.
#[derive(Clone)]
pub struct StripItem {
    /// The source file.
    pub path: PathBuf,
    /// The 320 thumbnail, once one arrived.
    pub texture: Option<egui::TextureHandle>,
}

/// What the board says about an image row it cannot paint as a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStatus {
    /// The texture is there, or still on its way.
    Ready,
    /// The local source file is gone, or a URL's stored file is.
    Missing,
    /// A render or a download failed.
    Failed,
    /// A URL image still waits for its download.
    Pending,
}

/// One image the board paints, in scene points.
#[derive(Clone)]
pub struct CanvasImageRow {
    /// The index of the item in the document.
    pub item: usize,
    /// The stored file, or empty while a URL image downloads.
    pub path: PathBuf,
    /// The link a URL image came from, or none for a local file.
    pub url: Option<String>,
    /// The frame before rotation.
    pub rect: Rect,
    /// Clockwise rotation in radians about the frame centre.
    pub rotation: f32,
    /// The part of the texture to show, with flips already applied. A flipped
    /// axis has its min and max swapped.
    pub uv: Rect,
    /// What the placeholder says when no texture paints.
    pub status: RowStatus,
    /// Whether the item is locked (it ignores moves and resizes).
    pub locked: bool,
    /// The texture at the wanted tier, once one arrived.
    pub texture: Option<egui::TextureHandle>,
}

/// The Canvas workspace.
pub struct CanvasView {
    /// The canvases the side panel lists.
    rows: Vec<CanvasRow>,
    /// The canvas the list highlights.
    selected: Option<PathBuf>,
    /// What the top bar says about the open canvas.
    state: SaveState,
    /// The visible board area, in scene points.
    scene: Rect,
    /// The zoom of the last frame, as a scale.
    zoom: f32,
    /// The choices since the last call.
    events: Vec<CanvasEvent>,
    /// The images the board paints, in z order.
    images: Vec<CanvasImageRow>,
    /// The folder the strip shows, or none.
    strip_folder: Option<PathBuf>,
    /// Whether the strip folder is a picked override.
    strip_overridden: bool,
    /// The images the strip shows.
    strip: Vec<StripItem>,
    /// The strip cell under a drag.
    dragging: Option<PathBuf>,
    /// The strip cells painted in the last frame.
    strip_visible: HashSet<PathBuf>,
    /// The strip cell rects of the last frame, for the drag tests.
    #[cfg(test)]
    strip_rects: Vec<Rect>,
    /// The board area of the last frame, in screen points.
    board_area: Rect,
    /// The union of every row's frame, refreshed by the last board paint.
    items_frame: Rect,
    /// The selected document item indices.
    selection: HashSet<usize>,
    /// The selection rectangle being dragged, as scene points.
    drag_select: Option<([f32; 2], [f32; 2])>,
    /// The move, resize, or rotate gesture in progress, if any.
    gesture: Option<gesture::Gesture>,
    /// The item in crop mode, if any.
    crop: Option<usize>,
    /// The crop drag in the item's unit square, while one runs.
    crop_drag: Option<([f32; 2], [f32; 2])>,
    /// The preview transforms of the gesture's items, keyed by item index.
    preview: HashMap<usize, ItemTransform>,
    /// A line the workspace shows under the canvas list, or none.
    notice: Option<String>,
    /// Whether another window owns the keyboard, so no board shortcut acts.
    keys_blocked: bool,
    /// The text items and notes the board paints.
    texts: Vec<CanvasTextRow>,
    /// The drawings the board paints.
    drawings: Vec<CanvasDrawingRow>,
    /// The drawing a tool drag is building.
    drawing: Option<draw::DrawingDrag>,
    /// The width a new drawing takes, in scene points.
    stroke_width: f32,
    /// The active tool.
    tool: Tool,
    /// The text editor, while one is open.
    editor: Option<text::TextEditor>,
    /// The size preset a new label takes.
    text_preset: tarragon_canvas::TextSize,
    /// The ink a new text item takes.
    ink: egui::Color32,
}

impl CanvasView {
    /// A view with no canvases and a board that fits a fresh canvas.
    #[must_use]
    pub fn new() -> Self {
        let scene = Rect::from_center_size(Pos2::ZERO, BOARD_SIZE);
        Self {
            rows: Vec::new(),
            selected: None,
            state: SaveState::None,
            scene,
            zoom: 1.0,
            events: Vec::new(),
            images: Vec::new(),
            strip_folder: None,
            strip_overridden: false,
            strip: Vec::new(),
            dragging: None,
            strip_visible: HashSet::new(),
            #[cfg(test)]
            strip_rects: Vec::new(),
            board_area: Rect::NOTHING,
            items_frame: Rect::NOTHING,
            selection: HashSet::new(),
            drag_select: None,
            gesture: None,
            crop: None,
            crop_drag: None,
            preview: HashMap::new(),
            notice: None,
            keys_blocked: false,
            texts: Vec::new(),
            drawings: Vec::new(),
            drawing: None,
            stroke_width: draw::WIDTHS[0],
            tool: Tool::Select,
            editor: None,
            text_preset: tarragon_canvas::TextSize::M,
            ink: tokens::CORAL_BRIGHT,
        }
    }

    /// Replace the listed canvases. The selection stays when its path is still
    /// listed.
    pub fn set_rows(&mut self, rows: Vec<CanvasRow>) {
        if let Some(selected) = &self.selected
            && !rows.iter().any(|row| &row.path == selected)
        {
            self.selected = None;
        }
        self.rows = rows;
    }

    /// Highlight `path`, or nothing.
    pub fn select(&mut self, path: Option<PathBuf>) {
        self.selected = path;
    }

    /// The highlighted canvas.
    #[cfg(test)]
    fn selected(&self) -> Option<&Path> {
        self.selected.as_deref()
    }

    /// Set what the top bar says about the open canvas.
    pub fn set_save_state(&mut self, state: SaveState) {
        self.state = state;
    }

    /// What the top bar says about the open canvas.
    #[must_use]
    pub fn save_state(&self) -> SaveState {
        self.state
    }

    /// Return the choices since the last call, and clear them.
    pub fn take_events(&mut self) -> Vec<CanvasEvent> {
        std::mem::take(&mut self.events)
    }

    /// Draw the list and the board.
    pub fn show(&mut self, ui: &mut Ui) {
        egui::Panel::left("tarragon-canvas-list")
            .exact_size(LIST_WIDTH)
            .resizable(false)
            .frame(panel_frame(
                tokens::BG_SECONDARY,
                Margin::symmetric(points(tokens::SPACING_M), points(tokens::SPACING_L)),
            ))
            .show(ui, |ui| self.list(ui));
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| self.board(ui));
    }

    /// Draw the canvas list and the image strip.
    fn list(&mut self, ui: &mut Ui) {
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
                        let selected = self.selected.as_deref() == Some(row.path.as_path());
                        let response = Self::draw_row(ui, &row, selected, index);
                        if response.clicked() {
                            self.selected = Some(row.path.clone());
                            self.events.push(CanvasEvent::Open(row.path));
                        }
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

    /// Draw one canvas row at the full width and report the click.
    fn draw_row(ui: &mut Ui, row: &CanvasRow, selected: bool, index: usize) -> Response {
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
        let response = ui.interact(
            rect,
            Id::new(("tarragon-canvas-row", index)),
            Sense::click(),
        );
        let (fill, mut text_color) = crate::sidebar::row::row_colors(selected, response.hovered());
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
        crate::sidebar::row::paint_name(
            painter,
            &name,
            rect.left() + ROW_PAD,
            rect.right() - ROW_PAD,
            rect,
            text_color,
            selected,
        );
        response.on_hover_cursor(CursorIcon::PointingHand)
    }

    /// Replace the images the board paints, in z order.
    pub fn set_images(&mut self, images: Vec<CanvasImageRow>) {
        self.images = images;
    }

    /// Replace the text items and notes the board paints.
    pub fn set_texts(&mut self, texts: Vec<CanvasTextRow>) {
        self.texts = texts;
    }

    /// Replace the drawings the board paints.
    pub fn set_drawings(&mut self, drawings: Vec<CanvasDrawingRow>) {
        self.drawings = drawings;
    }

    /// Replace the selected item indices.
    pub fn set_selection(&mut self, items: &[usize]) {
        self.selection = items.iter().copied().collect();
    }

    /// Tell the view whether another window owns the keyboard. A board
    /// shortcut stays off while one does, so a dialog never loses Delete or
    /// Ctrl+Z to the board.
    pub fn set_keys_blocked(&mut self, blocked: bool) {
        self.keys_blocked = blocked;
    }

    /// Drop any gesture, preview, rubber band, or crop mode, so a canvas
    /// switch leaves none behind.
    pub fn reset_gesture(&mut self) {
        self.gesture = None;
        self.preview.clear();
        self.drag_select = None;
        self.drawing = None;
        self.leave_crop();
        self.editor = None;
    }

    /// Enter crop mode on an image item.
    ///
    /// Any half-started gesture, preview, or rubber band drops first: the
    /// press before a double-click may already have started one, and crop
    /// mode owns the pointer from here.
    pub(super) fn enter_crop(&mut self, item: usize) {
        self.crop = Some(item);
        self.crop_drag = None;
        self.gesture = None;
        self.preview.clear();
        self.drag_select = None;
    }

    /// Whether the board shortcuts are off, for a test.
    #[cfg(test)]
    pub(crate) fn keys_blocked(&self) -> bool {
        self.keys_blocked
    }

    /// Set the folder the strip shows and whether it is a picked override.
    pub fn set_strip_folder(&mut self, folder: Option<PathBuf>, overridden: bool) {
        self.strip_folder = folder;
        self.strip_overridden = overridden;
    }

    /// Set the line the workspace shows under the canvas list, or clear it.
    pub fn set_notice(&mut self, notice: Option<String>) {
        self.notice = notice;
    }

    /// The line the workspace shows under the canvas list.
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Replace the images the strip shows.
    pub fn set_strip(&mut self, strip: Vec<StripItem>) {
        self.strip = strip;
    }

    /// The strip cells painted in the last frame.
    #[must_use]
    pub fn visible_strip_paths(&self) -> &HashSet<PathBuf> {
        &self.strip_visible
    }

    /// The scene point under a screen point, when it lies on the board.
    #[must_use]
    pub fn point_to_scene(&self, screen: Pos2) -> Option<[f32; 2]> {
        if !self.board_area.contains(screen) {
            return None;
        }
        let zoom = self.zoom.max(f32::EPSILON);
        let point = self.scene.center() + (screen - self.board_area.center()) / zoom;
        Some([point.x, point.y])
    }

    /// The visible board area, in scene points.
    #[must_use]
    pub fn visible_scene(&self) -> Rect {
        self.scene
    }

    /// The zoom of the last frame, as a scale.
    #[must_use]
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Replace the visible board area, for a test.
    #[cfg(test)]
    fn set_scene_rect(&mut self, scene: Rect) {
        self.scene = scene;
    }

    /// The rect of the strip cell at `index` in the last frame, for a test.
    #[cfg(test)]
    fn strip_rect(&self, index: usize) -> Rect {
        self.strip_rects[index]
    }
}

impl Default for CanvasView {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
