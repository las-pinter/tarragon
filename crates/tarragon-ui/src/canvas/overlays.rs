//! The board overlays: the minimap and the zoom bar.

use egui::{
    Align2, Area, Button, CornerRadius, FontId, Frame, Id, Margin, Order, Pos2, Rect, Sense,
    Stroke, StrokeKind, Ui, Vec2, vec2,
};

use super::CanvasView;
use super::board::min_scale;
use crate::theme::points;
use crate::tokens;

/// One press of a zoom button multiplies the zoom by this.
const ZOOM_STEP: f32 = 1.25;
/// The minimap size, in points.
pub(super) const MINIMAP_SIZE: Vec2 = Vec2::new(168.0, 104.0);
/// The gap between the minimap and the zoom bar, in points.
const OVERLAY_GAP: f32 = 8.0;
/// The room between the board edge and the overlays, in points.
const OVERLAY_INSET: f32 = 20.0;
/// The height of the zoom bar, in points.
const ZOOM_BAR_HEIGHT: f32 = 36.0;
/// The width of the zoom bar, in points.
const ZOOM_BAR_WIDTH: f32 = 172.0;
/// The width of the zoom percent label, in points.
const ZOOM_LABEL_WIDTH: f32 = 48.0;

impl CanvasView {
    /// Draw the minimap over the board's bottom-right corner.
    ///
    /// It draws in a foreground area, because the board items paint above the
    /// board's own layer.
    pub(super) fn minimap(&self, ui: &Ui, area: Rect) {
        let rect = Rect::from_min_size(
            Pos2::new(
                area.right() - OVERLAY_INSET - MINIMAP_SIZE.x,
                area.bottom() - OVERLAY_INSET - ZOOM_BAR_HEIGHT - OVERLAY_GAP - MINIMAP_SIZE.y,
            ),
            MINIMAP_SIZE,
        );
        Area::new(Id::new("tarragon-canvas-minimap"))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .show(ui.ctx(), |ui| {
                let (rect, _) = ui.allocate_exact_size(MINIMAP_SIZE, Sense::hover());
                let painter = ui.painter().with_clip_rect(rect);
                painter.rect_filled(
                    rect,
                    CornerRadius::same(tokens::RADIUS_L),
                    tokens::BG_TERTIARY,
                );
                // The scene joins the items, so the viewport marker still
                // fits when the view is larger than the content (after Fit).
                let bounds = self.items_bounds().union(self.scene);
                let map = |point: Pos2| {
                    rect.center() + (point - bounds.center()) * minimap_scale(rect, bounds)
                };
                let visible = Rect::from_min_max(map(self.scene.min), map(self.scene.max));
                painter.rect_stroke(
                    visible,
                    CornerRadius::same(tokens::RADIUS_XS),
                    Stroke::new(2.0, tokens::CORAL_BRIGHT),
                    StrokeKind::Inside,
                );
            });
    }

    /// Draw the zoom bar over the board's bottom-right corner.
    pub(super) fn zoom_bar(&mut self, ui: &mut Ui, area: Rect) {
        let rect = Rect::from_min_size(
            Pos2::new(
                area.right() - OVERLAY_INSET - ZOOM_BAR_WIDTH,
                area.bottom() - OVERLAY_INSET - ZOOM_BAR_HEIGHT,
            ),
            vec2(ZOOM_BAR_WIDTH, ZOOM_BAR_HEIGHT),
        );
        // The frame pads its content on both sides; size the content so the
        // frame stays inside `rect`.
        let pad = f32::from(points(tokens::SPACING_XS));
        Area::new(Id::new("tarragon-canvas-zoom"))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .show(ui.ctx(), |ui| {
                ui.set_clip_rect(rect);
                Frame::new()
                    .fill(tokens::BG_TERTIARY)
                    .corner_radius(CornerRadius::same(tokens::RADIUS_L))
                    .inner_margin(Margin::symmetric(points(tokens::SPACING_XS), 0))
                    .show(ui, |ui| {
                        ui.set_min_size(vec2(rect.width() - 2.0 * pad, ZOOM_BAR_HEIGHT));
                        let mut factor = None;
                        let mut fit = false;
                        let label_rect = ui
                            .horizontal_centered(|ui| {
                                if ui.add(Button::new("−").frame(false)).clicked() {
                                    factor = Some(1.0 / ZOOM_STEP);
                                }
                                let (rect, _) = ui.allocate_exact_size(
                                    vec2(ZOOM_LABEL_WIDTH, ZOOM_BAR_HEIGHT),
                                    Sense::hover(),
                                );
                                if ui.add(Button::new("+").frame(false)).clicked() {
                                    factor = Some(ZOOM_STEP);
                                }
                                if ui.add(Button::new("Fit").frame(false)).clicked() {
                                    fit = true;
                                }
                                rect
                            })
                            .inner;
                        if fit {
                            self.fit(area);
                        } else if let Some(factor) = factor {
                            self.zoom_by(factor, area);
                        }
                        if fit || factor.is_some() {
                            // The buttons run after the board paints, so the
                            // next frame and the label below need this frame's
                            // result.
                            self.zoom = super::board::scale_of(area, self.scene);
                            ui.ctx().request_repaint();
                        }
                        ui.painter().text(
                            label_rect.center(),
                            Align2::CENTER_CENTER,
                            format!("{:.0}%", self.zoom * 100.0),
                            FontId::proportional(tokens::SIZE_CAPTION),
                            tokens::TEXT_PRIMARY,
                        );
                    });
            });
    }
}

/// The scale of the minimap: `bounds` inside `rect` with a small margin.
fn minimap_scale(rect: Rect, bounds: Rect) -> f32 {
    min_scale(rect.shrink(tokens::SPACING_S), bounds.size())
}
