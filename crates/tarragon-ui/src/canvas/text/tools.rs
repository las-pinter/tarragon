//! The bottom tool bar and the size and ink choices above it.

use egui::{
    Align2, Area, Button, Color32, CornerRadius, Id, Margin, Order, Pos2, RichText, Sense, Stroke,
    Ui, vec2,
};

use super::{INKS, Tool};
use crate::canvas::draw::WIDTHS;
use tarragon_canvas::TextSize;

use crate::tokens;

/// Draw the tool buttons; report the clicked tool.
pub(super) fn tool_bar(ui: &Ui, at: Pos2, active: Tool) -> Option<Tool> {
    let mut chosen = None;
    Area::new(Id::new("tarragon-canvas-tools"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(tokens::BG_TERTIARY)
                .corner_radius(CornerRadius::same(tokens::RADIUS_M))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (label, tool) in [
                            ("Select", Tool::Select),
                            ("Pan", Tool::Pan),
                            ("Text", Tool::Text),
                            ("Sticky", Tool::Sticky),
                            ("Pen", Tool::Pen),
                            ("Arrow", Tool::Arrow),
                            ("Line", Tool::Line),
                            ("Rect", Tool::Rect),
                            ("Eraser", Tool::Eraser),
                        ] {
                            let colour = if active == tool {
                                tokens::CORAL_BRIGHT
                            } else {
                                tokens::TEXT_SECONDARY
                            };
                            let button = Button::new(
                                RichText::new(label)
                                    .size(tokens::SIZE_CAPTION)
                                    .color(colour),
                            );
                            if ui.add(button.frame(false)).clicked() {
                                chosen = Some(tool);
                            }
                        }
                    });
                });
        });
    chosen
}

/// Draw the size and ink choices; report the clicked ink and size.
pub(super) fn text_choices(
    ui: &Ui,
    at: Pos2,
    tool: Tool,
    size: TextSize,
    ink: Color32,
) -> (Option<Color32>, Option<TextSize>) {
    let mut chosen_ink = None;
    let mut chosen_size = None;
    Area::new(Id::new("tarragon-canvas-text-choices"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(tokens::BG_TERTIARY)
                .corner_radius(CornerRadius::same(tokens::RADIUS_M))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if tool == Tool::Text {
                            for (label, preset) in [
                                ("S", TextSize::S),
                                ("M", TextSize::M),
                                ("L", TextSize::L),
                                ("XL", TextSize::Xl),
                            ] {
                                let colour = if size == preset {
                                    tokens::CORAL_BRIGHT
                                } else {
                                    tokens::TEXT_SECONDARY
                                };
                                let button = Button::new(
                                    RichText::new(label)
                                        .size(tokens::SIZE_CAPTION)
                                        .color(colour),
                                );
                                if ui.add(button.frame(false)).clicked() {
                                    chosen_size = Some(preset);
                                }
                            }
                            ui.add_space(6.0);
                        }
                        for colour in INKS {
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                            ui.painter().circle_filled(rect.center(), 7.0, colour);
                            if ink == colour {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    8.5,
                                    Stroke::new(1.5, tokens::TEXT_PRIMARY),
                                );
                            }
                            if response.clicked() {
                                chosen_ink = Some(colour);
                            }
                        }
                    });
                });
        });
    (chosen_ink, chosen_size)
}

/// Draw the ink and width choices of a drawing tool; report the clicked ink
/// and width.
pub(super) fn draw_choices(
    ui: &Ui,
    at: Pos2,
    ink: Color32,
    width: f32,
) -> (Option<Color32>, Option<f32>) {
    let mut chosen_ink = None;
    let mut chosen_width = None;
    Area::new(Id::new("tarragon-canvas-draw-choices"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(tokens::BG_TERTIARY)
                .corner_radius(CornerRadius::same(tokens::RADIUS_M))
                .inner_margin(Margin::symmetric(6, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for colour in INKS {
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                            ui.painter().circle_filled(rect.center(), 7.0, colour);
                            if ink == colour {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    8.5,
                                    Stroke::new(1.5, tokens::TEXT_PRIMARY),
                                );
                            }
                            if response.clicked() {
                                chosen_ink = Some(colour);
                            }
                        }
                        ui.add_space(6.0);
                        for (label, points) in [("Thin", WIDTHS[0]), ("Thick", WIDTHS[1])] {
                            let colour = if (width - points).abs() < 0.5 {
                                tokens::CORAL_BRIGHT
                            } else {
                                tokens::TEXT_SECONDARY
                            };
                            let button = Button::new(
                                RichText::new(label)
                                    .size(tokens::SIZE_CAPTION)
                                    .color(colour),
                            );
                            if ui.add(button.frame(false)).clicked() {
                                chosen_width = Some(points);
                            }
                        }
                    });
                });
        });
    (chosen_ink, chosen_width)
}
