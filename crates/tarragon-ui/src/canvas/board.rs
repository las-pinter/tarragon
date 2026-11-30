//! The board: the scene, the dot grid, the minimap, the zoom bar, and the
//! geometry helpers. Selection lives in [`super::selection`].

use std::collections::HashMap;

use egui::containers::{DragPanButtons, Scene};
use egui::{
    Align2, Area, Button, CornerRadius, FontId, Frame, Id, Key, Margin, Modifiers, Order, Pos2,
    Rangef, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2,
};

use super::{CanvasImageRow, CanvasView, ItemTransform};
use crate::theme::points;
use crate::tokens;

/// The least zoom (5 %).
pub(super) const MIN_ZOOM: f32 = 0.05;
/// The most zoom (800 %).
pub(super) const MAX_ZOOM: f32 = 8.0;
/// The board a new, empty canvas fits to, in scene points.
pub(super) const BOARD_SIZE: Vec2 = Vec2::new(1440.0, 960.0);

/// The gap between two grid dots, in scene points.
const GRID_STEP: f32 = 24.0;
/// The painted radius of a grid dot, in points.
const DOT_RADIUS: f32 = 1.2;
/// The least on-screen gap before the grid stops drawing, in points. A tighter
/// grid costs tens of thousands of painted dots a frame.
const GRID_MIN_GAP: f32 = 12.0;
/// One press of a zoom button multiplies the zoom by this.
const ZOOM_STEP: f32 = 1.25;
/// The minimap size, in points.
const MINIMAP_SIZE: Vec2 = Vec2::new(168.0, 104.0);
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
/// The room around the board when Fit runs, in scene points.
const FIT_PAD: f32 = 48.0;
/// The room around the visible scene whose items still paint, as a fraction
/// of the visible size.
const CULL_MARGIN: f32 = 0.05;

impl CanvasView {
    /// Draw the board, its grid, and the overlays.
    pub(super) fn board(&mut self, ui: &mut Ui) {
        // A queued canvas switch replaces the open document after this frame;
        // the editor's text belongs to the open canvas, so commit it first.
        if self.editor.is_some()
            && self
                .events
                .iter()
                .any(|event| matches!(event, super::CanvasEvent::New | super::CanvasEvent::Open(_)))
        {
            self.commit_open_editor(ui.ctx());
        }
        let area = ui.available_rect_before_wrap();
        self.board_area = area;
        let scene = Scene::new()
            .zoom_range(Rangef::new(MIN_ZOOM, MAX_ZOOM))
            .drag_pan_buttons(DragPanButtons::MIDDLE);
        let images = &self.images;
        let texts = &self.texts;
        let drawings = &self.drawings;
        let editing = self.editor.as_ref().and_then(|editor| editor.item);
        let preview = &self.preview;
        let drag = self
            .drawing
            .as_ref()
            .map(|drag| (self.tool, drag, self.ink, self.stroke_width));
        let mut relink = None;
        let response = scene
            .show(ui, &mut self.scene, |ui| {
                // The scene sets the clip in its own coordinates after this
                // frame's pan and zoom, so the visible rect is exact, with a
                // small margin for rounding.
                let visible = ui.clip_rect().expand2(ui.clip_rect().size() * CULL_MARGIN);
                paint_items(
                    ui,
                    PaintRows {
                        images,
                        texts,
                        drawings,
                        visible,
                    },
                    preview,
                    editing,
                    &mut relink,
                );
                if let Some((tool, drag, ink, width)) = drag {
                    super::draw::paint_drag(ui, tool, drag, ink, width);
                }
            })
            .response;
        if let Some(item) = relink {
            self.events.push(super::CanvasEvent::Relink(item));
        }

        // A scene whose aspect differs from the area letterboxes, which would
        // leave the grid short of the panel edges. Keep the centre and the
        // scale, and give the visible region the area's aspect. A resize can
        // push the derived scale past a limit, while the scene clamps its own
        // rendering, so the stored scale takes the same clamp.
        let scale = scale_of(area, self.scene).clamp(MIN_ZOOM, MAX_ZOOM);
        if area.size() != Vec2::ZERO {
            self.scene = Rect::from_center_size(self.scene.center(), area.size() / scale);
        }
        self.zoom = scale;

        if (ui.input(|input| input.key_down(Key::Space)) || self.tool == super::Tool::Pan)
            && response.dragged_by(egui::PointerButton::Primary)
        {
            // The scene layer's transform already scales the delta into scene
            // units, as the scene's own pan does.
            self.scene = self.scene.translate(-response.drag_delta());
            ui.ctx().request_repaint();
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Num0)) {
            self.fit(area);
            ui.ctx().request_repaint();
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Num1)) {
            self.zoom_to(1.0, area);
            ui.ctx().request_repaint();
        }

        paint_grid(ui, area, self.scene);
        self.minimap(ui, area);
        self.zoom_bar(ui, area);
        self.finish_strip_drag(ui);
        self.tool_keys(ui);
        let was_editing = self.editor.is_some();
        self.text_editor(ui, &response);
        self.text_tool_input(ui, &response, was_editing);
        self.draw_input(ui, &response);
        self.crop_input(ui, &response);
        self.selection_input(ui, &response);
        self.paint_selection(ui, area);
        self.paint_crop(ui, area);
        self.actions(ui, area);
        self.tools(ui, area);
    }

    /// Report a strip drag released over the board.
    fn finish_strip_drag(&mut self, ui: &mut Ui) {
        if self.dragging.is_none() || !ui.input(|input| input.pointer.any_released()) {
            return;
        }
        let released = ui.input(|input| input.pointer.latest_pos());
        if let Some(path) = self.dragging.take()
            && let Some(at) = released.and_then(|pos| self.point_to_scene(pos))
        {
            self.events.push(super::CanvasEvent::DropImages {
                paths: vec![path],
                at,
            });
        }
    }

    /// Fit the content into `area`.
    pub(super) fn fit(&mut self, area: Rect) {
        let bounds = content_bounds();
        let wanted = bounds.size() + Vec2::splat(2.0 * FIT_PAD);
        let scale = min_scale(area, wanted);
        let visible = area.size() / scale.clamp(MIN_ZOOM, MAX_ZOOM);
        self.scene = Rect::from_center_size(bounds.center(), visible);
    }

    /// Set the zoom to `target`, keeping the centre of the board.
    pub(super) fn zoom_to(&mut self, target: f32, area: Rect) {
        let target = target.clamp(MIN_ZOOM, MAX_ZOOM);
        let visible = area.size() / target;
        self.scene = Rect::from_center_size(self.scene.center(), visible);
    }

    /// Multiply the zoom by `factor`, keeping the centre of the board.
    pub(super) fn zoom_by(&mut self, factor: f32, area: Rect) {
        self.zoom_to(scale_of(area, self.scene) * factor, area);
    }

    /// Draw the minimap over the board's bottom-right corner.
    ///
    /// It draws in a foreground area, because the board items paint above the
    /// board's own layer.
    fn minimap(&self, ui: &Ui, area: Rect) {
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
                let bounds = content_bounds();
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
    fn zoom_bar(&mut self, ui: &mut Ui, area: Rect) {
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
                            self.zoom = scale_of(area, self.scene);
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

/// The board a canvas shows when it holds nothing yet, in scene points.
pub(super) fn content_bounds() -> Rect {
    Rect::from_center_size(Pos2::ZERO, BOARD_SIZE)
}

/// The rows one paint pass walks and the scene it culls against.
#[derive(Clone, Copy)]
struct PaintRows<'a> {
    images: &'a [CanvasImageRow],
    texts: &'a [super::CanvasTextRow],
    drawings: &'a [super::CanvasDrawingRow],
    visible: Rect,
}

/// Paint the images, text items, and drawings in document order, so the item
/// order decides which of them covers which. The three row lists arrive
/// sorted by the item index, which the merge relies on.
fn paint_items(
    ui: &mut Ui,
    rows: PaintRows<'_>,
    preview: &HashMap<usize, ItemTransform>,
    editing: Option<usize>,
    relink: &mut Option<usize>,
) {
    let PaintRows {
        images,
        texts,
        drawings,
        visible,
    } = rows;
    let (mut image, mut text, mut drawing) = (0, 0, 0);
    loop {
        let pick = [
            images.get(image).map(|row| (row.item, 0_u8)),
            texts.get(text).map(|row| (row.item, 1_u8)),
            drawings.get(drawing).map(|row| (row.item, 2_u8)),
        ]
        .into_iter()
        .flatten()
        .min();
        let Some((_, kind)) = pick else {
            break;
        };
        match kind {
            0 => {
                let row = &images[image];
                let frame = preview
                    .get(&row.item)
                    .map_or(row.rect, |transform| ItemTransform::frame(transform).0);
                if reaches(frame, visible) {
                    paint_image(ui, row, preview, relink);
                }
                image += 1;
            }
            1 => {
                if reaches(texts[text].rect, visible) {
                    super::text::paint_text(ui, &texts[text], editing);
                }
                text += 1;
            }
            _ => {
                if reaches(drawings[drawing].frame(), visible) {
                    super::draw::paint_drawing(ui, &drawings[drawing]);
                }
                drawing += 1;
            }
        }
    }
}

/// Whether a turned frame can reach the visible scene. The frame's bounding
/// circle is the cheap test: the turned box never leaves it.
fn reaches(frame: Rect, visible: Rect) -> bool {
    if frame.width() < 0.0 || frame.height() < 0.0 {
        return false;
    }
    frame
        .expand(frame.size().length() / 2.0)
        .intersects(visible)
}

/// Paint one image row, or its placeholder. An item whose source is gone
/// shows the placeholder even when a texture of its last file still sits in
/// memory; an item whose texture has not arrived shows its frame, turned with
/// the item. A gesture's preview transform replaces an item's stored frame
/// while it drags.
fn paint_image(
    ui: &mut Ui,
    image: &CanvasImageRow,
    preview: &HashMap<usize, ItemTransform>,
    relink: &mut Option<usize>,
) {
    let (rect, rotation) = preview
        .get(&image.item)
        .map_or((image.rect, image.rotation), ItemTransform::frame);
    let texture = if image.missing {
        None
    } else {
        image.texture.as_ref()
    };
    let Some(texture) = texture else {
        let frame = egui::epaint::RectShape::new(
            rect,
            CornerRadius::same(tokens::RADIUS_M),
            tokens::BG_TERTIARY,
            Stroke::new(1.0, tokens::BORDER_SUBTLE),
            StrokeKind::Inside,
        )
        .with_angle(rotation);
        ui.painter().add(frame);
        if image.missing || image.failed {
            let label = if image.missing {
                "Missing"
            } else {
                "Can't load"
            };
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(tokens::SIZE_BODY),
                tokens::TEXT_SECONDARY,
            );
            let size = vec2(96.0, 30.0);
            let at = rect.center() + vec2(0.0, 30.0);
            let button = egui::Button::new(egui::RichText::new("Relink").size(tokens::SIZE_BODY));
            if ui.put(Rect::from_center_size(at, size), button).clicked() {
                *relink = Some(image.item);
            }
        }
        return;
    };
    let mut picture = egui::Image::new((texture.id(), rect.size())).uv(image.uv);
    if rotation != 0.0 {
        picture = picture.rotate(rotation, Vec2::splat(0.5));
    }
    picture.paint_at(ui, rect);
}

/// The on-screen scale of `scene` inside `area`.
pub(super) fn scale_of(area: Rect, scene: Rect) -> f32 {
    if scene.size() == Vec2::ZERO {
        return 1.0;
    }
    min_scale(area, scene.size())
}

/// The scale that fits `size` into `area` without letterboxing on either axis.
fn min_scale(area: Rect, size: Vec2) -> f32 {
    (area.size() / size).min_elem().max(f32::EPSILON)
}

/// The scale of the minimap: `bounds` inside `rect` with a small margin.
fn minimap_scale(rect: Rect, bounds: Rect) -> f32 {
    min_scale(rect.shrink(tokens::SPACING_S), bounds.size())
}

/// Paint the dot grid of `scene` over `area`.
fn paint_grid(ui: &Ui, area: Rect, scene: Rect) {
    let scale = scale_of(area, scene);
    let gap = GRID_STEP * scale;
    if gap < GRID_MIN_GAP {
        return;
    }
    let painter = ui.painter().with_clip_rect(area);
    let center = scene.center();
    let screen = area.center();
    let first = |low: f32| (low / GRID_STEP).floor();
    let x0 = first(scene.min.x);
    let y0 = first(scene.min.y);
    let x1 = (scene.max.x / GRID_STEP).ceil();
    let y1 = (scene.max.y / GRID_STEP).ceil();
    let color = tokens::SURFACE_HOVER;
    let mut x = x0;
    while x <= x1 {
        let px = screen.x + (x * GRID_STEP - center.x) * scale;
        let mut y = y0;
        while y <= y1 {
            let py = screen.y + (y * GRID_STEP - center.y) * scale;
            painter.circle_filled(Pos2::new(px, py), DOT_RADIUS, color);
            y += 1.0;
        }
        x += 1.0;
    }
}
