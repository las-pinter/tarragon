//! The board selection: primary-click selection of every item kind, the
//! rubber band, the move gesture for every kind, the image resize and rotate
//! gestures, and the selection chrome (frames, corner handles, the rotate
//! handle, and the info chip).
//!
//! Input is read from raw primary-pointer state and the scene point under the
//! pointer, because an egui drag only starts after its own threshold. Painting
//! runs in a foreground layer in screen space, so the outline and handles keep
//! a constant size at every zoom and never take the pointer.
//!
//! The view uses `tarragon-canvas` for the turned-frame hit test and for the
//! resize and rotation math, so it stays in step with the model.

use egui::{
    Color32, CornerRadius, FontId, Id, Key, LayerId, Order, Painter, Pos2, Rect, Response, Stroke,
    StrokeKind, Ui, Vec2,
};
use tarragon_canvas::{Handle, Transform};

use super::geometry::corners_of;
use super::gesture::Gesture;
use super::{CanvasImageRow, CanvasView, ItemTransform};
use crate::tokens;

/// The side of a selection handle, in points.
const HANDLE_SIZE: f32 = 8.0;
/// How near a corner handle a press must be to resize, in points.
const HANDLE_HIT: f32 = 7.0;
/// The gap from an item's top edge to the rotate handle, in points.
const ROTATE_GAP: f32 = 28.0;
/// The radius of the rotate handle, in points.
const ROTATE_RADIUS: f32 = 6.0;
/// How near the rotate handle a press must be, in points.
const ROTATE_HIT: f32 = 10.0;
/// The gap between an item's corner and its info chip, in points.
const CHIP_GAP: f32 = 24.0;
/// The padding inside the info chip, in points.
const CHIP_PAD: f32 = 6.0;
/// The longest name the info chip shows, in characters.
const CHIP_NAME_CHARS: usize = 40;
/// The room between a text or a drawing and its selection outline, in
/// points.
const OUTLINE_PAD: f32 = 4.0;
/// How near zero a rotation must be to read as none in the info chip.
const NO_ROTATION: f32 = 1e-4;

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
            if let Some(gesture) = self.gesture_at(point) {
                self.gesture = Some(gesture);
                self.preview.clear();
            } else if self.item_at(point).is_none() {
                self.drag_select = Some((point, point));
            }
        }
        if down {
            if let (Some(gesture), Some(point)) = (&self.gesture, scene) {
                self.preview = gesture
                    .transforms(point, shift)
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
            if let Some(gesture) = self.gesture.take() {
                if let Some(point) = scene {
                    let changes = gesture.changed(point, shift);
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
                *row = row.moved_to(change);
            }
        }
    }

    /// The gesture a press at `point` starts, in scene points.
    fn gesture_at(&self, point: [f32; 2]) -> Option<Gesture> {
        let zoom = self.zoom.max(f32::EPSILON);
        if let Some(row) = self.single_unlocked() {
            let start = row_transform(row);
            if let Some(handle) = self.corner_handle_at(row, point, HANDLE_HIT / zoom) {
                return Some(Gesture::resizing(start, handle, point));
            }
            if near(
                point,
                self.rotate_handle(row, ROTATE_GAP / zoom),
                ROTATE_HIT / zoom,
            ) {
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

    /// The corner handle a press at `point` grabs, within `tolerance`.
    fn corner_handle_at(
        &self,
        row: &CanvasImageRow,
        point: [f32; 2],
        tolerance: f32,
    ) -> Option<Handle> {
        let corners = self.frame_corners(row);
        let handles = [
            Handle::TopLeft,
            Handle::TopRight,
            Handle::BottomRight,
            Handle::BottomLeft,
        ];
        handles
            .into_iter()
            .zip(corners)
            .find_map(|(handle, corner)| (near(point, corner, tolerance)).then_some(handle))
    }

    /// The scene point of the rotate handle, above the item's top edge.
    fn rotate_handle(&self, row: &CanvasImageRow, gap: f32) -> [f32; 2] {
        let corners = self.frame_corners(row);
        let top = midpoint(corners[0], corners[1]);
        let (rect, _) = self.frame_of(row);
        let centre = [rect.center().x, rect.center().y];
        let direction = unit(top, centre);
        [top[0] + direction[0] * gap, top[1] + direction[1] * gap]
    }

    /// The turned corners of an item's frame, using the preview when a gesture
    /// is on.
    fn frame_corners(&self, row: &CanvasImageRow) -> [[f32; 2]; 4] {
        let (rect, rotation) = self.frame_of(row);
        corners_of(rect, rotation)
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

    /// Paint the selection frames, handles, rotate handle, info chip, and
    /// selection rectangle above the board, at a constant screen size.
    pub(super) fn paint_selection(&self, ui: &Ui, area: Rect) {
        if self.selection.is_empty() && self.drag_select.is_none() {
            return;
        }
        if self.crop.is_some() {
            // Crop mode shows only its own chrome.
            return;
        }
        let layer = LayerId::new(Order::Foreground, Id::new("tarragon-canvas-selection"));
        let painter = ui.ctx().layer_painter(layer).with_clip_rect(area);
        let stroke = Stroke::new(2.0, tokens::CORAL_BRIGHT);
        let single = if self.selection.len() == 1 {
            self.images
                .iter()
                .find(|row| self.selection.contains(&row.item))
        } else {
            None
        };
        for pick in self.selected_picks() {
            let (rect, rotation) = self.pick_frame(&pick);
            let super::pick::Shape::Image(row) = pick.shape else {
                // A text or a drawing shows its box, with room for its line.
                let outline = Rect::from_two_pos(
                    self.scene_to_screen([rect.min.x, rect.min.y]),
                    self.scene_to_screen([rect.max.x, rect.max.y]),
                )
                .expand(OUTLINE_PAD);
                painter.rect_stroke(outline, CornerRadius::ZERO, stroke, StrokeKind::Outside);
                continue;
            };
            let corners: Vec<Pos2> = corners_of(rect, rotation)
                .iter()
                .map(|point| self.scene_to_screen(*point))
                .collect();
            painter.add(egui::Shape::convex_polygon(
                corners.clone(),
                Color32::TRANSPARENT,
                stroke,
            ));
            if let Some(single) = single
                && single.item == row.item
                && !row.locked
            {
                for corner in &corners {
                    painter.rect_filled(
                        Rect::from_center_size(*corner, Vec2::splat(HANDLE_SIZE)),
                        CornerRadius::ZERO,
                        tokens::TEXT_PRIMARY,
                    );
                }
                // The rotate handle sits above the top edge on a short stem.
                let top = midpoint_pos(corners[0], corners[1]);
                let centre = midpoint_pos(corners[0], corners[2]);
                let direction = unit_pos(top, centre);
                let handle = top + direction * ROTATE_GAP;
                painter.line_segment([top, handle], Stroke::new(1.5, tokens::CORAL_BRIGHT));
                painter.circle_filled(handle, ROTATE_RADIUS, tokens::TEXT_PRIMARY);
                painter.circle_stroke(
                    handle,
                    ROTATE_RADIUS,
                    Stroke::new(1.5, tokens::CORAL_BRIGHT),
                );
            }
            if single.is_some_and(|single| single.item == row.item) {
                self.paint_chip(&painter, row);
            }
        }
        if let Some((from, to)) = self.drag_select {
            let band = Rect::from_two_pos(self.scene_to_screen(from), self.scene_to_screen(to));
            painter.rect_stroke(band, CornerRadius::ZERO, stroke, StrokeKind::Inside);
        }
    }

    /// Paint the info chip of one selected image below its bottom-left corner.
    fn paint_chip(&self, painter: &Painter, row: &CanvasImageRow) {
        let mut name = match &row.url {
            // A link has no file name; its last segment names it.
            Some(url) => url
                .rsplit('/')
                .next()
                .unwrap_or(url)
                .split(['?', '#'])
                .next()
                .unwrap_or_default()
                .to_owned(),
            None => row
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        // A link segment has no file-system length limit.
        if name.chars().count() > CHIP_NAME_CHARS {
            name = name.chars().take(CHIP_NAME_CHARS).collect::<String>() + "…";
        }
        let (rect, rotation) = self.frame_of(row);
        let size = format!("{:.0} × {:.0}", rect.width(), rect.height());
        let text = if rotation.abs() < NO_ROTATION {
            format!("{name}  {size}")
        } else {
            let degrees = rotation.to_degrees();
            format!("{name}  {degrees:.0}° · {size}")
        };
        let galley = painter.layout_no_wrap(
            text,
            FontId::proportional(tokens::SIZE_CAPTION),
            tokens::TEXT_PRIMARY,
        );
        // Anchor to the turned bottom-left corner, so the chip follows
        // rotation and never meets the toolbar above the frame.
        let corner = self.scene_to_screen(corners_of(rect, rotation)[3]);
        let at = Pos2::new(corner.x, corner.y + CHIP_GAP);
        let chip = Rect::from_min_size(at, galley.size() + Vec2::splat(2.0 * CHIP_PAD));
        painter.rect_filled(
            chip,
            CornerRadius::same(tokens::RADIUS_M),
            tokens::BG_TERTIARY,
        );
        painter.galley(
            chip.min + Vec2::splat(CHIP_PAD),
            galley,
            tokens::TEXT_PRIMARY,
        );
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

/// The transform an item starts a gesture from.
fn row_transform(row: &CanvasImageRow) -> ItemTransform {
    ItemTransform {
        item: row.item,
        pos: [row.rect.min.x, row.rect.min.y],
        size: [row.rect.width(), row.rect.height()],
        rotation: row.rotation,
    }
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

/// The midpoint of two screen points.
fn midpoint_pos(a: Pos2, b: Pos2) -> Pos2 {
    Pos2::new(a.x.midpoint(b.x), a.y.midpoint(b.y))
}

/// The unit vector from `from` to `to`, in screen points.
fn unit_pos(to: Pos2, from: Pos2) -> Vec2 {
    let delta = to - from;
    delta / delta.length().max(f32::EPSILON)
}
