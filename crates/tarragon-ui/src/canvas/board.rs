//! The board: the scene, the dot grid, and the geometry helpers. Selection
//! lives in [`super::selection`]; the overlays in [`super::overlays`].

use std::collections::HashMap;

use egui::containers::{DragPanButtons, Scene};
use egui::{
    Align2, CornerRadius, FontId, Key, Modifiers, Pos2, Rangef, Rect, Stroke, StrokeKind, Ui, Vec2,
    vec2,
};

use super::{CanvasImageRow, CanvasView, ItemTransform, turned_bounds};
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
        if !self.has_canvas() {
            // Only the card and a strip drop act: no tools, minimap, or zoom.
            // Settled here too, so a drop maps to the point the opened
            // canvas shows under the pointer.
            self.settle_scene(area);
            self.empty_board(ui, area);
            self.finish_strip_drag(ui);
            return;
        }
        let scene = Scene::new()
            .zoom_range(Rangef::new(MIN_ZOOM, MAX_ZOOM))
            .drag_pan_buttons(DragPanButtons::MIDDLE);
        let images = &self.images;
        let texts = &self.texts;
        let drawings = &self.drawings;
        let editing = self.editor.as_ref().and_then(|editor| editor.item);
        let preview = &self.preview;
        let live = self.end_drag.as_ref().map(|drag| &drag.row);
        let drag = self
            .drawing
            .as_ref()
            .map(|drag| (self.tool, drag, self.ink, self.stroke_width));
        let mut repair = None;
        let mut content = Rect::NOTHING;
        let response = scene
            .show(ui, &mut self.scene, |ui| {
                // The scene sets the clip in its own coordinates after this
                // frame's pan and zoom, so the visible rect is exact, with a
                // small margin for rounding.
                let visible = ui.clip_rect().expand2(ui.clip_rect().size() * CULL_MARGIN);
                content = paint_items(
                    ui,
                    PaintRows {
                        images,
                        texts,
                        drawings,
                        live,
                        visible,
                    },
                    preview,
                    editing,
                    &mut repair,
                );
                if let Some((tool, drag, ink, width)) = drag {
                    super::draw::paint_drag(ui, tool, drag, ink, width);
                }
            })
            .response;
        self.items_frame = content;
        if let Some(repair) = repair {
            let event = match repair {
                Repair::Relink(item) => super::CanvasEvent::Relink(item),
                Repair::Retry(item) => super::CanvasEvent::Retry(item),
            };
            self.events.push(event);
        }

        self.settle_scene(area);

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
        self.double_click_edit(ui, &response);
        self.board_menu(ui, &response);
        self.paint_selection(ui, area);
        self.paint_crop(ui, area);
        self.actions(ui, area);
        self.tools(ui, area);
    }

    /// Give the visible scene the aspect of `area` and keep the zoom in step.
    fn settle_scene(&mut self, area: Rect) {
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
    }

    /// Report a strip drag released over the board. The ghost fades where
    /// it was let go.
    fn finish_strip_drag(&mut self, ui: &mut Ui) {
        if self.dragging.is_none() || !ui.input(|input| input.pointer.any_released()) {
            return;
        }
        let released = ui.input(|input| input.pointer.latest_pos());
        let Some(drag) = self.dragging.take() else {
            return;
        };
        if let Some(at) = released.and_then(|pos| self.point_to_scene(pos)) {
            self.events.push(super::CanvasEvent::DropImages {
                paths: vec![drag.path.clone()],
                at,
            });
        }
        self.fading = Some(drag.fading());
    }

    /// Fit the items into `area`, or the empty board when there are none.
    pub(super) fn fit(&mut self, area: Rect) {
        let bounds = self.items_bounds();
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
}

/// The board a canvas shows when it holds nothing yet, in scene points.
pub(super) fn content_bounds() -> Rect {
    Rect::from_center_size(Pos2::ZERO, BOARD_SIZE)
}

impl CanvasView {
    /// The bounds every item occupies, turned boxes included, as the last
    /// board paint gathered them; the empty board when the canvas holds
    /// nothing yet or no board has painted.
    pub(super) fn items_bounds(&self) -> Rect {
        if self.items_frame.is_positive() {
            self.items_frame
        } else {
            content_bounds()
        }
    }
}

/// The repair a placeholder's button asks for.
#[derive(Clone, Copy)]
enum Repair {
    /// Point a missing local image at a file.
    Relink(usize),
    /// Download a failed URL image again.
    Retry(usize),
}

/// The rows one paint pass walks and the scene it culls against.
#[derive(Clone, Copy)]
struct PaintRows<'a> {
    images: &'a [CanvasImageRow],
    texts: &'a [super::CanvasTextRow],
    drawings: &'a [super::CanvasDrawingRow],
    /// The line an end drag is moving, painted in place of its row.
    live: Option<&'a super::CanvasDrawingRow>,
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
    repair: &mut Option<Repair>,
) -> Rect {
    let PaintRows {
        images,
        texts,
        drawings,
        live,
        visible,
    } = rows;
    let (mut image, mut text, mut drawing) = (0, 0, 0);
    let mut content = Rect::NOTHING;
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
                content = content.union(turned_bounds(row.rect, row.rotation));
                let frame = preview
                    .get(&row.item)
                    .map_or(row.rect, |transform| ItemTransform::frame(transform).0);
                if reaches(frame, visible) {
                    paint_image(ui, row, preview, repair);
                }
                image += 1;
            }
            1 => {
                let row = &texts[text];
                content = content.union(row.rect);
                // A move preview paints the item where the drag has it.
                let moved = preview
                    .get(&row.item)
                    .map(|transform| super::CanvasTextRow {
                        rect: transform.frame().0,
                        ..row.clone()
                    });
                let row = moved.as_ref().unwrap_or(row);
                if reaches(row.rect, visible) {
                    super::text::paint_text(ui, row, editing);
                }
                text += 1;
            }
            _ => {
                let row = &drawings[drawing];
                content = content.union(row.frame());
                let moved = preview
                    .get(&row.item)
                    .map(|transform| row.fitted_to(transform));
                let row = match (moved.as_ref(), live) {
                    (Some(moved), _) => moved,
                    (None, Some(live)) if live.item == row.item => live,
                    (None, _) => row,
                };
                if reaches(row.frame(), visible) {
                    super::draw::paint_drawing(ui, row);
                }
                drawing += 1;
            }
        }
    }
    content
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
///
/// The placeholder names its state: a missing file offers Relink, a failed
/// URL offers Retry, and a URL that still downloads says so.
fn paint_image(
    ui: &mut Ui,
    image: &CanvasImageRow,
    preview: &HashMap<usize, ItemTransform>,
    repair: &mut Option<Repair>,
) {
    let (rect, rotation) = preview
        .get(&image.item)
        .map_or((image.rect, image.rotation), ItemTransform::frame);
    let texture = if image.status == super::RowStatus::Missing {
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
        // A URL's stored file can come back, so its placeholder offers a
        // download; a local file needs a new path.
        let retry = image.url.is_some();
        let (label, button) = match image.status {
            super::RowStatus::Missing => ("Missing", Some(if retry { "Retry" } else { "Relink" })),
            super::RowStatus::Failed => {
                ("Can't load", Some(if retry { "Retry" } else { "Relink" }))
            }
            super::RowStatus::Pending => ("Loading…", None),
            super::RowStatus::Ready => ("", None),
        };
        if !label.is_empty() {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(tokens::SIZE_BODY),
                tokens::TEXT_SECONDARY,
            );
        }
        if let Some(button_label) = button {
            let size = vec2(96.0, 30.0);
            let at = rect.center() + vec2(0.0, 30.0);
            let button =
                egui::Button::new(egui::RichText::new(button_label).size(tokens::SIZE_BODY));
            if ui.put(Rect::from_center_size(at, size), button).clicked() {
                *repair = Some(if image.url.is_some() {
                    Repair::Retry(image.item)
                } else {
                    Repair::Relink(image.item)
                });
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
pub(super) fn min_scale(area: Rect, size: Vec2) -> f32 {
    (area.size() / size).min_elem().max(f32::EPSILON)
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
