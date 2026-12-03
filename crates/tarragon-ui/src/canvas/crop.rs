//! Crop mode: enter on a double-click or the toolbar's Crop button, drag a
//! rectangle inside the image, and leave with Enter or a click outside.
//!
//! The board paints the item's stored crop stretched across its frame, so the
//! frame shows the current crop. A drag is therefore composed with the shown
//! window through the row's texture rectangle: it selects a part of what the
//! user sees, and the crop is stored as fractions of the source image. The
//! view reports one crop per drag; the app records it as one undo step.

use egui::{Color32, CornerRadius, Key, LayerId, Order, Pos2, Rect, Response, Shape, Stroke, Ui};

use tarragon_canvas::{Crop, clamp_crop};

use super::selection::row_contains;
use super::{CanvasEvent, CanvasImageRow, CanvasView};
use crate::tokens;

/// The side of a crop corner handle, in points.
const CROP_HANDLE: f32 = 8.0;
/// The alpha of the dimming outside the crop, from 0 to 255.
const DIM_ALPHA: u8 = 120;
/// The whole frame, as a window in frame fractions.
const FULL_FRAME: Crop = Crop {
    x: 0.0,
    y: 0.0,
    width: 1.0,
    height: 1.0,
};

impl CanvasView {
    /// Read crop-mode input: the double-click that enters, the drag that sets
    /// the crop, and Enter or a click outside that leaves.
    pub(super) fn crop_input(&mut self, ui: &Ui, response: &Response) {
        if self.tool != super::Tool::Select {
            // Crop mode belongs to the select tool.
            return;
        }
        if self.crop.is_none() {
            // A crop applies to one unlocked image; a group or a locked item
            // has no window to drag. The topmost item decides, so a locked
            // image over another never enters on the one beneath it.
            if response.double_clicked()
                && let Some(point) = self.pointer_scene(ui)
                && let Some(item) = self.item_at(point)
                && self
                    .images
                    .iter()
                    .find(|row| row.item == item)
                    .is_some_and(|row| !row.locked)
            {
                self.enter_crop(item);
                ui.ctx().request_repaint();
            }
            return;
        }
        let Some(item) = self.crop else { return };
        let row = self.images.iter().find(|row| row.item == item);
        let (pressed, down, released, pos, space) = ui.input(|input| {
            (
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.pointer.primary_released(),
                input.pointer.interact_pos(),
                input.key_down(Key::Space),
            )
        });
        // Enter is claimed canvas-wide while the mode is on, unless a window
        // or a focused text field holds the keyboard.
        if !self.keys_blocked
            && !ui.ctx().text_edit_focused()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Enter))
        {
            self.leave_crop();
            return;
        }
        let Some(row) = row else {
            // The item left the board, so the mode leaves with it.
            self.leave_crop();
            return;
        };
        if space {
            // Space+drag pans; it never sets a crop.
            self.crop_drag = None;
            return;
        }
        let point = pos.and_then(|pos| self.point_to_scene(pos));
        if pressed {
            // A drag starts only over the board inside the image; any other
            // press, even on a panel or an overlay, is outside it and leaves.
            if response.hovered()
                && let Some(point) = point
                && row_contains(row, point)
            {
                let local = frame_fraction(row, point);
                self.crop_drag = Some((local, local));
            } else {
                self.leave_crop();
                return;
            }
        }
        if down && let (Some((start, _)), Some(point)) = (self.crop_drag, point) {
            self.crop_drag = Some((start, frame_fraction(row, point)));
        }
        if released
            && let Some((start, end)) = self.crop_drag.take()
            && let Some(crop) = crop_from_drag(row, start, end)
        {
            self.events.push(CanvasEvent::Crop { item, crop });
        }
    }

    /// Leave crop mode without reporting a crop.
    ///
    /// A half-started gesture, preview, or rubber band drops with it, so a
    /// press that leaves the mode cannot finish as a move.
    pub(super) fn leave_crop(&mut self) {
        self.crop = None;
        self.crop_drag = None;
        self.gesture = None;
        self.end_drag = None;
        self.preview.clear();
        self.drag_select = None;
    }

    /// Whether the item at `item` is in crop mode, for a test.
    #[cfg(test)]
    pub(super) fn cropping(&self) -> Option<usize> {
        self.crop
    }

    /// Paint the crop chrome: the crop rectangle, its corner handles, and the
    /// dimming outside it while the image is unrotated.
    pub(super) fn paint_crop(&self, ui: &Ui, area: Rect) {
        let Some(item) = self.crop else { return };
        let Some(row) = self.images.iter().find(|row| row.item == item) else {
            return;
        };
        let (rect, rotation) = self.frame_of(row);
        // The shown window: the drag when one runs, else the whole frame,
        // because the board already paints the stored crop across it.
        let window = self
            .crop_drag
            .and_then(|(start, end)| shown_window(start, end))
            .unwrap_or(FULL_FRAME);
        let painter = ui
            .ctx()
            .layer_painter(LayerId::new(
                Order::Foreground,
                egui::Id::new("tarragon-canvas-crop"),
            ))
            .with_clip_rect(area);
        let stroke = Stroke::new(2.0, tokens::CORAL_BRIGHT);
        if rotation.abs() < 1e-4 {
            // An unrotated frame maps its scene rect straight to a screen rect.
            let frame = self.screen_rect(rect);
            let crop = self.screen_rect(crop_rect(rect, window));
            dim_outside(&painter, frame, crop);
            painter.rect_stroke(crop, CornerRadius::ZERO, stroke, egui::StrokeKind::Inside);
            // The four corner handles, as a constant screen size.
            for corner in crop_corners(&crop) {
                painter.rect_filled(
                    Rect::from_center_size(corner, egui::Vec2::splat(CROP_HANDLE)),
                    CornerRadius::ZERO,
                    tokens::TEXT_PRIMARY,
                );
            }
        } else {
            // A turned image shows the outline through its turned corners.
            let corners: Vec<Pos2> = local_corners(window)
                .iter()
                .map(|&local| {
                    let scene = scene_of_local(rect, rotation, local);
                    self.scene_to_screen(scene)
                })
                .collect();
            painter.add(Shape::convex_polygon(
                corners.clone(),
                Color32::TRANSPARENT,
                stroke,
            ));
            for corner in &corners {
                painter.rect_filled(
                    Rect::from_center_size(*corner, egui::Vec2::splat(CROP_HANDLE)),
                    CornerRadius::ZERO,
                    tokens::TEXT_PRIMARY,
                );
            }
        }
    }

    /// The scene point under the pointer, when the board holds it.
    fn pointer_scene(&self, ui: &Ui) -> Option<[f32; 2]> {
        ui.input(|input| input.pointer.interact_pos())
            .and_then(|pos| self.point_to_scene(pos))
    }

    /// A scene rect as a screen rect, for an unrotated frame.
    fn screen_rect(&self, rect: Rect) -> Rect {
        Rect::from_min_max(
            self.scene_to_screen([rect.min.x, rect.min.y]),
            self.scene_to_screen([rect.max.x, rect.max.y]),
        )
    }
}

/// A scene point as fractions of the item's own frame, turning it back.
fn frame_fraction(row: &CanvasImageRow, point: [f32; 2]) -> [f32; 2] {
    let rect = row.rect;
    let centre = rect.center();
    let (sin, cos) = (-row.rotation).sin_cos();
    let dx = point[0] - centre.x;
    let dy = point[1] - centre.y;
    let x = centre.x + dx * cos - dy * sin;
    let y = centre.y + dx * sin + dy * cos;
    [
        (x - rect.min.x) / rect.width(),
        (y - rect.min.y) / rect.height(),
    ]
}

/// A frame fraction as a texture fraction, through the row's texture
/// rectangle, so a flip mirrors the mapping with the shown image.
fn texture_point(row: &CanvasImageRow, local: [f32; 2]) -> (f32, f32) {
    let uv = row.uv;
    (
        uv.min.x + local[0] * (uv.max.x - uv.min.x),
        uv.min.y + local[1] * (uv.max.y - uv.min.y),
    )
}

/// The scene point of a local fraction, turned with the item.
fn scene_of_local(rect: Rect, rotation: f32, local: [f32; 2]) -> [f32; 2] {
    let centre = rect.center();
    let dx = local[0] * rect.width() - rect.width() / 2.0;
    let dy = local[1] * rect.height() - rect.height() / 2.0;
    let (sin, cos) = rotation.sin_cos();
    [
        centre.x + dx * cos - dy * sin,
        centre.y + dx * sin + dy * cos,
    ]
}

/// The fractions of the crop's four corners, from the top-left clockwise.
fn local_corners(crop: Crop) -> [[f32; 2]; 4] {
    [
        [crop.x, crop.y],
        [crop.x + crop.width, crop.y],
        [crop.x + crop.width, crop.y + crop.height],
        [crop.x, crop.y + crop.height],
    ]
}

/// The crop as a scene rect of an unrotated frame.
fn crop_rect(rect: Rect, crop: Crop) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            rect.min.x + crop.x * rect.width(),
            rect.min.y + crop.y * rect.height(),
        ),
        egui::Vec2::new(crop.width * rect.width(), crop.height * rect.height()),
    )
}

/// The corners of a rect, from the top-left clockwise.
fn crop_corners(rect: &Rect) -> [Pos2; 4] {
    [rect.min, rect.right_top(), rect.max, rect.left_bottom()]
}

/// Dim everything of `frame` but the `window`, both in screen points, for an
/// unrotated image.
fn dim_outside(painter: &egui::Painter, frame: Rect, window: Rect) {
    let dim = Color32::from_black_alpha(DIM_ALPHA);
    let strips = [
        Rect::from_min_max(frame.min, Pos2::new(frame.max.x, window.min.y)),
        Rect::from_min_max(Pos2::new(frame.min.x, window.max.y), frame.max),
        Rect::from_min_max(
            Pos2::new(frame.min.x, window.min.y),
            Pos2::new(window.min.x, window.max.y),
        ),
        Rect::from_min_max(
            Pos2::new(window.max.x, window.min.y),
            Pos2::new(frame.max.x, window.max.y),
        ),
    ];
    for strip in strips {
        if strip.width() > 0.0 && strip.height() > 0.0 {
            painter.rect_filled(strip, CornerRadius::ZERO, dim);
        }
    }
}

/// The drag's window as fractions of the shown frame, or none when the drag
/// covers no area.
fn shown_window(start: [f32; 2], end: [f32; 2]) -> Option<Crop> {
    let left = start[0].min(end[0]).clamp(0.0, 1.0);
    let top = start[1].min(end[1]).clamp(0.0, 1.0);
    let right = start[0].max(end[0]).clamp(0.0, 1.0);
    let bottom = start[1].max(end[1]).clamp(0.0, 1.0);
    if right - left <= 0.0 || bottom - top <= 0.0 {
        return None;
    }
    Some(Crop {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

/// The crop a drag from `start` to `end` asks for. The drag runs over the
/// shown frame, which is the item's current crop stretched across it, so the
/// window maps through the texture rectangle before it is stored. The result
/// takes the model's minimum size.
fn crop_from_drag(row: &CanvasImageRow, start: [f32; 2], end: [f32; 2]) -> Option<Crop> {
    let shown = shown_window(start, end)?;
    let (left, top) = texture_point(row, [shown.x, shown.y]);
    let (right, bottom) = texture_point(row, [shown.x + shown.width, shown.y + shown.height]);
    let x = left.min(right).clamp(0.0, 1.0);
    let y = top.min(bottom).clamp(0.0, 1.0);
    let x2 = left.max(right).clamp(0.0, 1.0);
    let y2 = top.max(bottom).clamp(0.0, 1.0);
    Some(clamp_crop(Crop {
        x,
        y,
        width: x2 - x,
        height: y2 - y,
    }))
}
