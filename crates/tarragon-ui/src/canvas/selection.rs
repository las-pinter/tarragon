//! The board selection: primary-click selection of every item kind, the
//! rubber band, the move gesture for every kind, the image resize and rotate
//! gestures, and the selection chrome (frames, corner handles, the rotate
//! handle, and the info chip, painted by [`super::chrome`]).
//!
//! Input is read from raw primary-pointer state and the scene point under the
//! pointer, because an egui drag only starts after its own threshold. Painting
//! runs in a foreground layer in screen space, so the outline and handles keep
//! a constant size at every zoom and never take the pointer.
//!
//! The view uses `tarragon-canvas` for the turned-frame hit test and for the
//! resize and rotation math, so it stays in step with the model.

use egui::{Key, Pos2, Rect, Response, Ui};
use tarragon_canvas::{Handle, Transform};

use super::chrome::OUTLINE_PAD;
use super::geometry::corners_of;
use super::gesture::Gesture;
use super::pick::Shape;
use super::{CanvasImageRow, CanvasView, ItemTransform};

/// The side of a selection handle, in points.
pub(super) const HANDLE_SIZE: f32 = 8.0;
/// How near a corner handle a press must be to resize, in points.
const HANDLE_HIT: f32 = 7.0;
/// The gap from an item's top edge to the rotate handle, in points.
pub(super) const ROTATE_GAP: f32 = 28.0;
/// How near the rotate handle a press must be, in points.
const ROTATE_HIT: f32 = 10.0;

impl CanvasView {
    /// Read primary clicks and drags on the board into selection and transform
    /// events.
    ///
    /// A click on an item selects it (Shift keeps the rest); a click on the
    /// empty board clears the selection; a drag on the empty board draws a
    /// selection rectangle. A press on a selected, unlocked item, a corner
    /// handle, or the rotate handle starts a move, resize, or rotation whose
    /// preview paints until release. Space+drag pans and changes nothing.
    pub(super) fn selection_input(&mut self, ui: &Ui, response: &Response) {
        let (pressed, down, released, pos, shift, space) = ui.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.pointer.primary_released(),
                input.pointer.interact_pos(),
                input.modifiers.shift,
                input.key_down(Key::Space),
            )
        });
        if self.crop.is_some() {
            // Crop mode owns the pointer; the crop module reads it.
            return;
        }
        if self.tool != super::Tool::Select || self.editor.is_some() {
            // A text tool owns the pointer, and an open editor owns the board
            // until it commits; the text module reads both.
            return;
        }
        if space {
            // Space+drag pans; drop any band or gesture so the pan changes
            // nothing.
            self.drag_select = None;
            self.gesture = None;
            self.end_drag = None;
            self.preview.clear();
            return;
        }
        let scene = self.scene_at(pos);
        // A press on an overlay (the minimap or the zoom bar) is not a board
        // press, so a gesture starts only while the scene is hovered.
        if pressed
            && response.hovered()
            && let Some(point) = scene
        {
            if self.start_end_drag(point) {
                // The end handle takes the press before a move of the line.
            } else if let Some(gesture) = self.gesture_at(point) {
                self.gesture = Some(gesture);
                self.preview.clear();
            } else if self.item_at(point).is_none() {
                self.drag_select = Some((point, point));
            }
        }
        if down {
            if let (true, Some(point)) = (self.end_drag.is_some(), scene) {
                self.follow_end_drag(point);
            } else if let (Some(gesture), Some(point)) = (&self.gesture, scene) {
                let mut transforms = gesture.transforms(point, shift);
                if let Some(handle) = gesture.handle() {
                    self.fit_label_resize(ui.ctx(), handle, &mut transforms);
                }
                self.preview = transforms
                    .into_iter()
                    .map(|transform| (transform.item, transform))
                    .collect();
            } else if let Some((start, _)) = self.drag_select
                && let Some(point) = scene
            {
                self.drag_select = Some((start, point));
            }
        }
        if released {
            if self.end_drag.is_some() {
                self.finish_end_drag(scene);
            } else if let Some(gesture) = self.gesture.take() {
                if let Some(point) = scene {
                    let mut changes = gesture.changed(point, shift);
                    if let Some(handle) = gesture.handle() {
                        self.fit_label_resize(ui.ctx(), handle, &mut changes);
                    }
                    if !changes.is_empty() {
                        // The app applies the event after this frame paints, so
                        // keep the rows at the new place until it republishes
                        // them; otherwise the chrome flashes at the old place.
                        self.place_rows(&changes);
                        self.events
                            .push(super::CanvasEvent::TransformItems(changes));
                    }
                }
                self.preview.clear();
            } else if let Some((start, end)) = self.drag_select.take() {
                let band =
                    Rect::from_two_pos(Pos2::new(start[0], start[1]), Pos2::new(end[0], end[1]));
                if band.width() > 0.0 || band.height() > 0.0 {
                    let covered = self.items_in(band);
                    self.events.push(super::CanvasEvent::SelectRect(covered));
                }
            }
        }
        if response.clicked()
            && let Some(point) = scene
        {
            match self.item_at(point) {
                Some(item) => self.events.push(super::CanvasEvent::Select {
                    item,
                    additive: shift,
                }),
                None => self.events.push(super::CanvasEvent::ClearSelection),
            }
        }
    }

    /// Move the rows to the transforms a finished gesture committed.
    fn place_rows(&mut self, changes: &[ItemTransform]) {
        for change in changes {
            if let Some(row) = self.images.iter_mut().find(|row| row.item == change.item) {
                (row.rect, row.rotation) = change.frame();
            } else if let Some(row) = self.texts.iter_mut().find(|row| row.item == change.item) {
                row.rect = change.frame().0;
            } else if let Some(row) = self.drawings.iter_mut().find(|row| row.item == change.item) {
                *row = row.fitted_to(change);
            }
        }
    }

    /// The gesture a press at `point` starts, in scene points.
    fn gesture_at(&self, point: [f32; 2]) -> Option<Gesture> {
        let zoom = self.zoom.max(f32::EPSILON);
        if let Some(pick) = self.single_resizable() {
            let frame = self.pick_frame(&pick);
            let start = pick.start();
            // A drawing's handles sit on its outline, clear of its line.
            let handles = if let Shape::Drawing(_) = pick.shape {
                (frame.0.expand(OUTLINE_PAD / zoom), frame.1)
            } else {
                frame
            };
            if let Some(handle) = corner_handle_at(handles, point, HANDLE_HIT / zoom) {
                return Some(Gesture::resizing(start, handle, point));
            }
            // Only a picture turns.
            if pick.is_image()
                && near(
                    point,
                    rotate_handle(frame, ROTATE_GAP / zoom),
                    ROTATE_HIT / zoom,
                )
            {
                return Some(Gesture::rotating(start, point));
            }
        }
        // A press on a selected, unlocked item moves the whole selection.
        let tolerance = self.pick_tolerance();
        let movable: Vec<_> = self
            .selected_picks()
            .into_iter()
            .filter(|pick| !pick.locked)
            .collect();
        if !movable.iter().any(|pick| pick.contains(point, tolerance)) {
            return None;
        }
        let items: Vec<ItemTransform> = movable.iter().map(super::pick::Pick::start).collect();
        (!items.is_empty()).then(|| Gesture::moving(items, point))
    }

    /// The single selected image when it is unlocked, so it can resize or turn.
    pub(super) fn single_unlocked(&self) -> Option<&CanvasImageRow> {
        if self.selection.len() != 1 {
            return None;
        }
        let row = self
            .images
            .iter()
            .find(|row| self.selection.contains(&row.item))?;
        (!row.locked).then_some(row)
    }

    /// The frame of an item: its preview rect and rotation, else the row's.
    pub(super) fn frame_of(&self, row: &CanvasImageRow) -> (Rect, f32) {
        self.preview
            .get(&row.item)
            .map_or((row.rect, row.rotation), ItemTransform::frame)
    }

    /// The scene point under a screen point, when it lies on the board.
    fn scene_at(&self, screen: Option<Pos2>) -> Option<[f32; 2]> {
        screen.and_then(|screen| self.point_to_scene(screen))
    }

    /// The topmost item under `point`, in scene points, of any kind.
    pub(super) fn item_at(&self, point: [f32; 2]) -> Option<usize> {
        let tolerance = self.pick_tolerance();
        self.picks()
            .into_iter()
            .rev()
            .find(|pick| pick.contains(point, tolerance))
            .map(|pick| pick.item)
    }

    /// The items `band` meets, in scene points, in document order.
    fn items_in(&self, band: Rect) -> Vec<usize> {
        self.picks()
            .into_iter()
            .filter(|pick| pick.meets(band))
            .map(|pick| pick.item)
            .collect()
    }

    /// A scene point as a screen point, matching [`CanvasView::point_to_scene`].
    pub(super) fn scene_to_screen(&self, point: [f32; 2]) -> Pos2 {
        let zoom = self.zoom.max(f32::EPSILON);
        let centre = self.scene.center();
        let area = self.board_area.center();
        Pos2::new(
            area.x + (point[0] - centre.x) * zoom,
            area.y + (point[1] - centre.y) * zoom,
        )
    }
}

/// The item as the model sees it, for the turned-frame hit test.
fn row_model(row: &CanvasImageRow) -> Transform {
    Transform {
        pos: [row.rect.min.x, row.rect.min.y],
        size: [row.rect.width(), row.rect.height()],
        rotation: row.rotation,
        flip_h: false,
        flip_v: false,
        crop: None,
    }
}

/// Whether `point`, in scene points, falls inside the item's turned frame.
pub(super) fn row_contains(row: &CanvasImageRow, point: [f32; 2]) -> bool {
    row_model(row).contains(point)
}

/// Whether the turned frame of `row` meets the axis-aligned `band`, in scene
/// points, by a separating-axis test between two rectangles.
///
/// An axis-aligned bounding box would over-select a rotated item whenever the
/// rotation is not a multiple of 90 degrees, so the test uses the turned
/// frame's own axes as well.
pub(super) fn turned_meets_band(row: &CanvasImageRow, band: Rect) -> bool {
    let centre = row.rect.center();
    let (sin, cos) = row.rotation.sin_cos();
    // The turned frame's local axes and half extents.
    let (ux, uy) = (cos, sin);
    let (vx, vy) = (-sin, cos);
    let half_width = row.rect.width() / 2.0;
    let half_height = row.rect.height() / 2.0;
    // The band's centre, half extents, and offset from the item.
    let band_centre = band.center();
    let band_half_width = band.width() / 2.0;
    let band_half_height = band.height() / 2.0;
    let offset = [centre.x - band_centre.x, centre.y - band_centre.y];
    // The four candidate separating axes: the band's two, and the frame's two.
    for (ax, ay) in [(1.0, 0.0), (0.0, 1.0), (ux, uy), (vx, vy)] {
        let reach_item =
            half_width * (ux * ax + uy * ay).abs() + half_height * (vx * ax + vy * ay).abs();
        let reach_band = band_half_width * ax.abs() + band_half_height * ay.abs();
        if (offset[0] * ax + offset[1] * ay).abs() > reach_item + reach_band {
            return false;
        }
    }
    true
}

/// The midpoint of two scene points.
fn midpoint(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0].midpoint(b[0]), a[1].midpoint(b[1])]
}

/// The unit vector from `from` to `to`, in scene points.
fn unit(to: [f32; 2], from: [f32; 2]) -> [f32; 2] {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let length = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
    [dx / length, dy / length]
}

/// Whether `a` is within `tolerance` of `b`, in scene points.
fn near(a: [f32; 2], b: [f32; 2], tolerance: f32) -> bool {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy <= tolerance * tolerance
}

/// The corner handle of `frame` a press at `point` grabs, within `tolerance`.
fn corner_handle_at(frame: (Rect, f32), point: [f32; 2], tolerance: f32) -> Option<Handle> {
    let handles = [
        Handle::TopLeft,
        Handle::TopRight,
        Handle::BottomRight,
        Handle::BottomLeft,
    ];
    handles
        .into_iter()
        .zip(corners_of(frame.0, frame.1))
        .find_map(|(handle, corner)| near(point, corner, tolerance).then_some(handle))
}

/// The scene point of the rotate handle, `gap` above the frame's top edge.
fn rotate_handle(frame: (Rect, f32), gap: f32) -> [f32; 2] {
    let corners = corners_of(frame.0, frame.1);
    let top = midpoint(corners[0], corners[1]);
    let centre = [frame.0.center().x, frame.0.center().y];
    let direction = unit(top, centre);
    [top[0] + direction[0] * gap, top[1] + direction[1] * gap]
}
