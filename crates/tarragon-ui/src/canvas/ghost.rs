//! The ghost of a strip drag: a see-through copy of the thumbnail that
//! follows the pointer, grows over the board to the size and place the image
//! will take, and fades once let go.

use std::path::PathBuf;

use egui::{Color32, Context, CornerRadius, Id, LayerId, Order, Pos2, Rect, TextureHandle, Vec2};
use tarragon_canvas::drop_grid;

use super::CanvasView;
use crate::tokens;

/// The opacity of the ghost.
const GHOST_ALPHA: f32 = 0.6;
/// The time the ghost takes to grow onto the board or shrink off it.
const GROW_SECONDS: f32 = 0.12;
/// The time the ghost takes to fade once let go.
const FADE_SECONDS: f32 = 0.18;
/// The width of the outline the ghost takes over the board, in points.
const OUTLINE_WIDTH: f32 = 1.5;

/// A strip drag in progress.
pub(super) struct StripDrag {
    /// The dragged file.
    pub(super) path: PathBuf,
    /// Its thumbnail, if one arrived.
    texture: Option<TextureHandle>,
    /// Width over height, from the thumbnail; square without one.
    aspect: f32,
    /// The thumbnail cell, placed relative to the pointer.
    grab: Rect,
    /// The rect the ghost took in the last frame.
    shown: Rect,
    /// The last place over the board, so leaving it shrinks from there.
    target: Rect,
}

/// A let-go ghost, fading where it was.
pub(super) struct Fading {
    texture: Option<TextureHandle>,
    rect: Rect,
}

impl StripDrag {
    /// A drag of `path` that started on the cell `cell` with the pointer at
    /// `pointer`.
    pub(super) fn new(
        path: PathBuf,
        texture: Option<TextureHandle>,
        cell: Rect,
        pointer: Pos2,
    ) -> Self {
        let aspect = texture.as_ref().map_or(1.0, |texture| {
            let size = texture.size_vec2();
            if size.y > 0.0 { size.x / size.y } else { 1.0 }
        });
        let grab = cell.translate(-pointer.to_vec2());
        Self {
            path,
            texture,
            aspect,
            grab,
            shown: cell,
            target: cell,
        }
    }

    /// The ghost the drag leaves when it ends.
    pub(super) fn fading(self) -> Fading {
        Fading {
            texture: self.texture,
            rect: self.shown,
        }
    }
}

impl CanvasView {
    /// The screen rect an image of `aspect` takes when dropped at `pointer`,
    /// or none beside the board. It follows the app's drop grid.
    pub(super) fn drop_rect(&self, pointer: Pos2, aspect: f32) -> Option<Rect> {
        let at = self.point_to_scene(pointer)?;
        let placement = drop_grid(at, &[aspect]).into_iter().next()?;
        let min = self.board_area.center()
            + (Pos2::from(placement.pos) - self.scene.center()) * self.zoom;
        Some(Rect::from_min_size(
            min,
            Vec2::from(placement.size) * self.zoom,
        ))
    }

    /// Paint the ghost of the drag, or the fading one, above everything.
    pub(super) fn paint_ghost(&mut self, ctx: &Context) {
        let id = Id::new("tarragon-canvas-ghost");
        let live =
            ctx.animate_bool_with_time(id.with("live"), self.dragging.is_some(), FADE_SECONDS);
        let layer = ctx.layer_painter(LayerId::new(Order::Tooltip, id));
        let pointer = ctx.input(|input| input.pointer.latest_pos());
        if let (Some(aspect), Some(pointer)) =
            (self.dragging.as_ref().map(|drag| drag.aspect), pointer)
        {
            let target = self.drop_rect(pointer, aspect);
            let grow = ctx.animate_bool_with_time(id.with("grow"), target.is_some(), GROW_SECONDS);
            let Some(drag) = &mut self.dragging else {
                return;
            };
            if let Some(target) = target {
                drag.target = target;
            }
            let small = drag.grab.translate(pointer.to_vec2());
            let rect = lerp_rect(small, drag.target, grow);
            drag.shown = rect;
            paint(
                &layer,
                drag.texture.as_ref(),
                rect,
                GHOST_ALPHA * live,
                grow,
            );
        } else if let Some(fading) = &self.fading {
            if live <= 0.0 {
                self.fading = None;
            } else {
                paint(
                    &layer,
                    fading.texture.as_ref(),
                    fading.rect,
                    GHOST_ALPHA * live,
                    0.0,
                );
            }
        }
    }

    /// The rect the ghost took in the last frame, for a test.
    #[cfg(test)]
    pub(super) fn ghost_rect(&self) -> Option<Rect> {
        self.dragging
            .as_ref()
            .map(|drag| drag.shown)
            .or_else(|| self.fading.as_ref().map(|fading| fading.rect))
    }
}

/// The rect `t` of the way from `from` to `to`.
fn lerp_rect(from: Rect, to: Rect, t: f32) -> Rect {
    Rect::from_min_max(from.min.lerp(to.min, t), from.max.lerp(to.max, t))
}

/// Paint one ghost at `alpha`, with a coral outline as it lands on the board.
fn paint(
    painter: &egui::Painter,
    texture: Option<&TextureHandle>,
    rect: Rect,
    alpha: f32,
    over: f32,
) {
    let radius = CornerRadius::same(tokens::RADIUS_XS);
    let tint = Color32::WHITE.gamma_multiply(alpha);
    if let Some(texture) = texture {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(texture.id(), rect, uv, tint);
    } else {
        painter.rect_filled(rect, radius, tokens::BG_TERTIARY.gamma_multiply(alpha));
    }
    if over > 0.0 {
        painter.rect_stroke(
            rect,
            radius,
            egui::Stroke::new(
                OUTLINE_WIDTH,
                tokens::CORAL_STRONG.gamma_multiply(alpha * over),
            ),
            egui::StrokeKind::Outside,
        );
    }
}
