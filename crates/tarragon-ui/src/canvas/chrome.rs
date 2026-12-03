//! The selection chrome: each selected item's outline, the corner handles of
//! a single resizable item, the end handles of a single arrow or line, an
//! image's rotate handle and info chip, and the selection rectangle. It paints
//! in a foreground layer in screen space, so it keeps one size at every zoom
//! and never takes the pointer.

use egui::{
    Color32, CornerRadius, FontId, Id, LayerId, Order, Painter, Pos2, Rect, Stroke, StrokeKind, Ui,
    Vec2,
};

use super::ends::END_RADIUS;
use super::geometry::corners_of;
use super::pick::Shape;
use super::selection::{HANDLE_SIZE, ROTATE_GAP};
use super::{CanvasImageRow, CanvasView};
use crate::tokens;

/// The radius of the rotate handle, in points.
const ROTATE_RADIUS: f32 = 6.0;
/// The gap between an item's corner and its info chip, in points.
const CHIP_GAP: f32 = 24.0;
/// The padding inside the info chip, in points.
const CHIP_PAD: f32 = 6.0;
/// The longest name the info chip shows, in characters.
const CHIP_NAME_CHARS: usize = 40;
/// How near zero a rotation must be to read as none in the info chip.
const NO_ROTATION: f32 = 1e-4;
/// The room between a drawing and its selection outline, in points.
pub(super) const OUTLINE_PAD: f32 = 4.0;

impl CanvasView {
    /// Paint the selection frames, handles, rotate handle, info chip, and
    /// selection rectangle above the board, at a constant screen size.
    pub(super) fn paint_selection(&self, ui: &Ui, area: Rect) {
        if self.selection.is_empty() && self.drag_select.is_none() {
            return;
        }
        if self.crop.is_some() || self.editor.is_some() {
            // Crop mode shows only its own chrome, and an open editor stands
            // in for the item it edits.
            return;
        }
        let layer = LayerId::new(Order::Foreground, Id::new("tarragon-canvas-selection"));
        let painter = ui.ctx().layer_painter(layer).with_clip_rect(area);
        let stroke = Stroke::new(2.0, tokens::CORAL_BRIGHT);
        let single = self.single_resizable().map(|pick| pick.item);
        let line = self.single_line().map(|row| self.live_line(row));
        for pick in self.selected_picks() {
            let (rect, rotation) = self.pick_frame(&pick);
            let mut corners: Vec<Pos2> = corners_of(rect, rotation)
                .iter()
                .map(|point| self.scene_to_screen(*point))
                .collect();
            if let Shape::Drawing(_) = pick.shape {
                // A drawing's box is its points; the outline clears its line,
                // and its handles sit on the outline.
                let outline = Rect::from_two_pos(corners[0], corners[2]).expand(OUTLINE_PAD);
                painter.rect_stroke(outline, CornerRadius::ZERO, stroke, StrokeKind::Outside);
                corners = vec![
                    outline.left_top(),
                    outline.right_top(),
                    outline.right_bottom(),
                    outline.left_bottom(),
                ];
            } else {
                painter.add(egui::Shape::convex_polygon(
                    corners.clone(),
                    Color32::TRANSPARENT,
                    stroke,
                ));
            }
            if self.selection.len() == 1
                && let Shape::Image(row) = pick.shape
            {
                self.paint_chip(&painter, row);
            }
            if let Some(line) = line.filter(|line| line.item == pick.item)
                && let Some((from, to)) = line.ends()
            {
                for end in [from, to] {
                    let centre = self.scene_to_screen(end);
                    painter.circle_filled(centre, END_RADIUS, tokens::TEXT_PRIMARY);
                    painter.circle_stroke(
                        centre,
                        END_RADIUS,
                        Stroke::new(1.5, tokens::CORAL_BRIGHT),
                    );
                }
            }
            if single != Some(pick.item) {
                continue;
            }
            for corner in &corners {
                painter.rect_filled(
                    Rect::from_center_size(*corner, Vec2::splat(HANDLE_SIZE)),
                    CornerRadius::ZERO,
                    tokens::TEXT_PRIMARY,
                );
            }
            if pick.is_image() {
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

/// The midpoint of two screen points.
fn midpoint_pos(a: Pos2, b: Pos2) -> Pos2 {
    Pos2::new(a.x.midpoint(b.x), a.y.midpoint(b.y))
}

/// The unit vector from `from` to `to`, in screen points.
fn unit_pos(to: Pos2, from: Pos2) -> Vec2 {
    let delta = to - from;
    delta / delta.length().max(f32::EPSILON)
}
