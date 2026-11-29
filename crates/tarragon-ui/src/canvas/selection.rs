//! The board selection: primary-click selection, the rubber band, and the
//! selection frames, handles, and info chip.
//!
//! Input is read from raw primary-pointer state and the scene point under the
//! pointer, because an egui drag only starts after its own threshold. Painting
//! runs in a foreground layer in screen space, so the outline and handles keep
//! a constant size at every zoom and never take the pointer.
//!
//! The view has no `tarragon-canvas` dependency, so the turned-frame hit test
//! and corner math are re-derived here. Keep them in step with the model's
//! geometry (rotation clockwise about the centre).

use egui::{
    Color32, CornerRadius, FontId, Id, Key, LayerId, Order, Painter, Pos2, Rect, Response, Stroke,
    StrokeKind, Ui, Vec2,
};

use super::{CanvasImageRow, CanvasView};
use crate::tokens;

/// The side of a selection handle, in points.
const HANDLE_SIZE: f32 = 8.0;
/// The gap between an item's corner and its info chip, in points.
const CHIP_GAP: f32 = 24.0;
/// The padding inside the info chip, in points.
const CHIP_PAD: f32 = 6.0;
/// How near zero a rotation must be to read as none in the info chip.
const NO_ROTATION: f32 = 1e-4;

impl CanvasView {
    /// Read primary clicks and drags on the board into selection events.
    ///
    /// A click on an item selects it (Shift keeps the rest); a click on the
    /// empty board clears the selection; a drag on the empty board draws a
    /// selection rectangle and selects the items it covers in the scene.
    /// Space+drag pans, so it never starts or extends a selection.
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
        if space {
            // Space+drag pans; drop any band so the pan changes no selection.
            self.drag_select = None;
            return;
        }
        let scene = self.scene_at(pos);
        // A press on the empty board starts a selection rectangle. A press on
        // an overlay (the minimap or the zoom bar) is not a board press.
        if pressed
            && response.hovered()
            && let Some(point) = scene
            && self.item_at(point).is_none()
        {
            self.drag_select = Some((point, point));
        }
        if down
            && let Some((start, _)) = self.drag_select
            && let Some(point) = scene
        {
            self.drag_select = Some((start, point));
        }
        // A band that moved selects what it covers; one that never moved is a
        // click, handled below.
        if released && let Some((start, end)) = self.drag_select.take() {
            let band = Rect::from_two_pos(Pos2::new(start[0], start[1]), Pos2::new(end[0], end[1]));
            if band.width() > 0.0 || band.height() > 0.0 {
                let covered = self.items_in(band);
                self.events.push(super::CanvasEvent::SelectRect(covered));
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

    /// The scene point under a screen point, when it lies on the board.
    fn scene_at(&self, screen: Option<Pos2>) -> Option<[f32; 2]> {
        screen.and_then(|screen| self.point_to_scene(screen))
    }

    /// The topmost item whose turned frame holds `point`, in scene points.
    fn item_at(&self, point: [f32; 2]) -> Option<usize> {
        self.images
            .iter()
            .rev()
            .find(|row| row_contains(row, point))
            .map(|row| row.item)
    }

    /// The items whose turned frame meets `band`, in scene points.
    fn items_in(&self, band: Rect) -> Vec<usize> {
        let mut items: Vec<usize> = self
            .images
            .iter()
            .filter(|row| turned_meets_band(row, band))
            .map(|row| row.item)
            .collect();
        items.sort_unstable();
        items
    }

    /// A scene point as a screen point, matching [`CanvasView::point_to_scene`].
    fn scene_to_screen(&self, point: [f32; 2]) -> Pos2 {
        let zoom = self.zoom.max(f32::EPSILON);
        let centre = self.scene.center();
        let area = self.board_area.center();
        Pos2::new(
            area.x + (point[0] - centre.x) * zoom,
            area.y + (point[1] - centre.y) * zoom,
        )
    }

    /// Paint the selection frames, handles, info chip, and selection rectangle
    /// above the board, at a constant screen size.
    pub(super) fn paint_selection(&self, ui: &Ui, area: Rect) {
        if self.selection.is_empty() && self.drag_select.is_none() {
            return;
        }
        let layer = LayerId::new(Order::Foreground, Id::new("tarragon-canvas-selection"));
        let painter = ui.ctx().layer_painter(layer).with_clip_rect(area);
        let stroke = Stroke::new(2.0, tokens::CORAL_BRIGHT);
        let mut single = None;
        for row in &self.images {
            if !self.selection.contains(&row.item) {
                continue;
            }
            single = if self.selection.len() == 1 {
                Some(row)
            } else {
                None
            };
            let corners: Vec<Pos2> = row_corners(row)
                .iter()
                .map(|point| self.scene_to_screen(*point))
                .collect();
            painter.add(egui::Shape::convex_polygon(
                corners.clone(),
                Color32::TRANSPARENT,
                stroke,
            ));
            for corner in corners {
                painter.rect_filled(
                    Rect::from_center_size(corner, Vec2::splat(HANDLE_SIZE)),
                    CornerRadius::ZERO,
                    tokens::TEXT_PRIMARY,
                );
            }
        }
        if let Some(row) = single {
            self.paint_chip(&painter, row);
        }
        if let Some((from, to)) = self.drag_select {
            let band = Rect::from_two_pos(self.scene_to_screen(from), self.scene_to_screen(to));
            painter.rect_stroke(band, CornerRadius::ZERO, stroke, StrokeKind::Inside);
        }
    }

    /// Paint the info chip of one selected image above its top-left corner.
    fn paint_chip(&self, painter: &Painter, row: &CanvasImageRow) {
        let name = row
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let size = format!("{:.0} × {:.0}", row.rect.width(), row.rect.height());
        let text = if row.rotation.abs() < NO_ROTATION {
            format!("{name}  {size}")
        } else {
            let degrees = row.rotation.to_degrees();
            format!("{name}  {degrees:.0}° · {size}")
        };
        let galley = painter.layout_no_wrap(
            text,
            FontId::proportional(tokens::SIZE_CAPTION),
            tokens::TEXT_PRIMARY,
        );
        // Anchor to the turned top-left corner, so the chip follows rotation.
        let corner = self.scene_to_screen(row_corners(row)[0]);
        let at = Pos2::new(
            corner.x,
            corner.y - CHIP_GAP - galley.size().y - 2.0 * CHIP_PAD,
        );
        let rect = Rect::from_min_size(at, galley.size() + Vec2::splat(2.0 * CHIP_PAD));
        painter.rect_filled(
            rect,
            CornerRadius::same(tokens::RADIUS_M),
            tokens::BG_TERTIARY,
        );
        painter.galley(
            rect.min + Vec2::splat(CHIP_PAD),
            galley,
            tokens::TEXT_PRIMARY,
        );
    }
}

/// The four corners of an item's frame, turned with its rotation, in scene
/// points, starting at the top-left and going clockwise.
fn row_corners(row: &CanvasImageRow) -> [[f32; 2]; 4] {
    let centre = row.rect.center();
    let half_width = row.rect.width() / 2.0;
    let half_height = row.rect.height() / 2.0;
    let (sin, cos) = row.rotation.sin_cos();
    let turn = |x: f32, y: f32| [centre.x + x * cos - y * sin, centre.y + x * sin + y * cos];
    [
        turn(-half_width, -half_height),
        turn(half_width, -half_height),
        turn(half_width, half_height),
        turn(-half_width, half_height),
    ]
}

/// Whether `point`, in scene points, falls inside the item's turned frame.
fn row_contains(row: &CanvasImageRow, point: [f32; 2]) -> bool {
    let centre = row.rect.center();
    let offset = [point[0] - centre.x, point[1] - centre.y];
    let (sin, cos) = row.rotation.sin_cos();
    let local = [
        offset[0] * cos + offset[1] * sin,
        -offset[0] * sin + offset[1] * cos,
    ];
    local[0].abs() <= row.rect.width() / 2.0 && local[1].abs() <= row.rect.height() / 2.0
}

/// Whether the turned frame of `row` meets the axis-aligned `band`, in scene
/// points, by a separating-axis test between two rectangles.
///
/// An axis-aligned bounding box would over-select a rotated item whenever the
/// rotation is not a multiple of 90 degrees, so the test uses the turned
/// frame's own axes as well.
fn turned_meets_band(row: &CanvasImageRow, band: Rect) -> bool {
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
