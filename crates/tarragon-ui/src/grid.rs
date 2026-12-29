//! Virtualized grid for the image library.
//!
//! The grid owns a fixed cell size. It builds a cell only when the cell is
//! inside the scroll viewport. An off-screen item costs no work.
//!
//! [`VirtualGrid::show_items`] paints a full tile and lets the scroll area
//! keep its own offset. [`VirtualGrid::show_at`] pins the offset for a
//! measurement. [`VirtualGrid::show`] reports the visible cells only, so a
//! caller can paint its own.

use std::ops::Range;

use egui::{Modifiers, PointerButton, Pos2, Rect, ScrollArea, Sense, Ui, Vec2, pos2, vec2};

use crate::{theme, tokens};

mod cell;
pub(crate) use cell::tile_id;
mod items;
mod scroll;
use scroll::MouseHold;
mod selection;

#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod scale_tests;
#[cfg(test)]
mod tests;

pub(crate) use cell::{ERROR_MARK_SIZE, paint_error, paint_format_badge, touching_corners};
pub use items::{GridItem, TileError, items_in_order};
pub use selection::Selection;

/// The narrowest grid track, in points: the page's `minmax(168px, 1fr)`.
const TRACK_MIN: f32 = 168.0;
/// The gap between two tiles across and down, in points.
const GAP: Vec2 = vec2(16.0, 20.0);
/// The room around the tiles, in points, so the selection and hover outlines
/// outside the thumbnail stay inside the scroll area's clip.
pub(crate) const EDGE: f32 = cell::OUTLINE_REACH;

/// Fixed geometry of one grid. All values are in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridMetrics {
    /// Number of columns. Zero is allowed; the grid then shows nothing.
    pub columns: usize,
    /// Width and height of one cell.
    pub cell: Vec2,
    /// Gap between two cells across and down. The gap is not added after the
    /// last cell.
    pub gap: Vec2,
}

impl GridMetrics {
    /// Distance from one cell origin to the next cell origin.
    #[must_use]
    pub fn stride(&self) -> Vec2 {
        self.cell + self.gap
    }

    /// Number of rows that hold `item_count` items.
    #[must_use]
    pub fn row_count(&self, item_count: usize) -> usize {
        if self.columns == 0 {
            return 0;
        }
        item_count.div_ceil(self.columns)
    }

    /// Full size of the grid content, including the scroll extent.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "a column count well below 2^23 stays exact in f32"
    )]
    pub fn content_size(&self, item_count: usize) -> Vec2 {
        let rows = self.row_count(item_count);
        if rows == 0 {
            return Vec2::ZERO;
        }
        let stride = self.stride();
        vec2(
            (self.columns as f32 * stride.x - self.gap.x).max(0.0),
            (rows as f32 * stride.y - self.gap.y).max(0.0),
        )
    }

    /// Rows that touch `viewport`. The caller clamps the range to the row count.
    #[must_use]
    pub fn visible_rows(&self, viewport: Rect) -> Range<usize> {
        let stride_y = self.stride().y;
        index_floor(viewport.min.y.max(0.0), stride_y)
            ..index_ceil(viewport.max.y.max(0.0), stride_y)
    }

    /// Columns that touch `viewport`. The range stays inside the column count.
    #[must_use]
    pub fn visible_cols(&self, viewport: Rect) -> Range<usize> {
        let stride_x = self.stride().x;
        let first = index_floor(viewport.min.x.max(0.0), stride_x).min(self.columns);
        let last = index_ceil(viewport.max.x.max(0.0), stride_x).min(self.columns);
        first..last
    }

    /// Rectangle of one cell, relative to the top left of the content.
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "a row or column count well below 2^23 stays exact in f32"
    )]
    pub fn cell_rect(&self, row: usize, col: usize) -> Rect {
        let stride = self.stride();
        Rect::from_min_size(
            pos2(col as f32 * stride.x, row as f32 * stride.y),
            self.cell,
        )
    }

    /// Stretch the cell width so `columns` tracks fill `width`.
    ///
    /// The thumbnail is square, so the cell is as tall as it is wide plus
    /// the name below. The column count is the largest track count that
    /// fits, so a narrow grid keeps one column. This matches the page's
    /// `minmax(168px, 1fr)` track.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "the column count is a small positive number"
    )]
    pub fn stretched(self, width: f32) -> Self {
        let columns = ((width + self.gap.x) / (TRACK_MIN + self.gap.x))
            .floor()
            .max(1.0) as usize;
        let gaps = self.gap.x * (columns.saturating_sub(1)) as f32;
        let cell_width = ((width - gaps) / columns as f32).max(TRACK_MIN);
        Self {
            columns,
            cell: vec2(cell_width, cell_width + cell::LABEL_BLOCK),
            gap: self.gap,
        }
    }
}

/// Where the scroll area of the grid stood after a frame, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollInfo {
    /// The vertical offset of the view.
    pub offset: f32,
    /// The full height of the grid content.
    pub content: f32,
    /// The height of the visible part.
    pub view: f32,
}

/// How one frame treats the scroll position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scroll {
    /// Keep the offset that the scroll area holds.
    Keep,
    /// Pin the offset to this many points.
    Pin(f32),
    /// Scroll once so the tile at this display position is in view.
    Reveal(usize),
}

/// The scroll bar style of the grid: a solid bar with a gap between the tiles
/// and the bar.
fn scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        bar_inner_margin: tokens::SPACING_S,
        ..egui::style::ScrollStyle::solid()
    }
}

/// The size of one grid cell.
#[must_use]
pub fn cell_size() -> Vec2 {
    vec2(TRACK_MIN, TRACK_MIN + cell::LABEL_BLOCK)
}

/// The grid geometry for an available `width`, in points.
///
/// The grid holds at least one column, however narrow the window is. The cell
/// width stretches so the last column fills the row.
#[must_use]
pub fn metrics_for(width: f32) -> GridMetrics {
    GridMetrics {
        columns: 1,
        cell: cell_size(),
        gap: GAP,
    }
    .stretched(width)
}

/// One cell click, with the modifier keys that were held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellClick {
    /// Index into the item slice.
    pub index: usize,
    /// Display position of the cell in the order slice.
    pub position: usize,
    /// The modifier keys held when the click arrived.
    pub modifiers: Modifiers,
}

/// The outcome of one painted frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GridResponse {
    /// Number of cells built this frame.
    pub painted: usize,
    /// The cell that got a press of the primary button this frame, if any.
    pub press: Option<CellClick>,
    /// The cell clicked this frame, if any.
    pub click: Option<CellClick>,
    /// The tile that got a double-click this frame, if any.
    pub double_click: Option<CellClick>,
    /// The tile that got a right-click this frame, if any.
    pub secondary_click: Option<CellClick>,
    /// Whether the grid area got a right-click that hit no cell this frame.
    pub empty_secondary_click: bool,
    /// Where the scroll area stood after this frame.
    pub scroll: ScrollInfo,
}

/// A grid over `item_count` items with a fixed cell geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualGrid {
    /// The fixed cell geometry.
    pub metrics: GridMetrics,
    /// Total number of items in the grid.
    pub item_count: usize,
}

impl VirtualGrid {
    /// Show the grid at a pinned scroll offset and paint only the visible cells.
    ///
    /// `scroll_y` is the vertical scroll position in points. A pinned offset
    /// ignores the scroll state of the area, so the grid cannot move by input.
    /// Use [`Self::show_interactive`] for a grid the user can scroll.
    pub fn show(
        self,
        ui: &mut Ui,
        scroll_y: f32,
        cell_ui: impl FnMut(&mut Ui, Rect, usize),
    ) -> usize {
        self.show_at(ui, scroll_y, cell_ui)
    }

    /// Paint only the visible cells at a pinned `scroll_y` in points.
    ///
    /// The function calls `cell_ui` once for each visible cell. It returns the
    /// number of cells it built. That count proves the grid virtualizes.
    pub fn show_at(
        self,
        ui: &mut Ui,
        scroll_y: f32,
        cell_ui: impl FnMut(&mut Ui, Rect, usize),
    ) -> usize {
        self.paint(ui, Scroll::Pin(scroll_y), cell_ui).0
    }

    /// Paint only the visible cells and let the scroll area keep the offset.
    ///
    /// The scroll position lives in egui state across frames, so a wheel turn or
    /// a scrollbar drag moves the grid. Use [`Self::show_at`] to pin the offset.
    pub fn show_interactive(self, ui: &mut Ui, cell_ui: impl FnMut(&mut Ui, Rect, usize)) -> usize {
        self.paint(ui, Scroll::Keep, cell_ui).0
    }

    /// Paint the visible cells. `scroll` says whether to keep, pin, or reveal.
    ///
    /// Returns the number of cells built, and whether a right-click hit the
    /// grid area but no cell. A click sensor under the cells takes the
    /// right-click only where no cell lies on top. It is not focusable. It
    /// takes clicks in the gaps, so a click a few points outside a tile no
    /// longer reaches the tile through the closest-widget fallback of egui.
    fn paint(
        self,
        ui: &mut Ui,
        scroll: Scroll,
        mut cell_ui: impl FnMut(&mut Ui, Rect, usize),
    ) -> (usize, bool, ScrollInfo) {
        let mut painted = 0usize;
        let mut empty_click = false;

        let mouse = MouseHold::begin(ui);
        let area = ScrollArea::vertical()
            .auto_shrink([false, false])
            .scroll_source(mouse.source());
        let area = match scroll {
            Scroll::Pin(scroll_y) => area.scroll_offset(vec2(0.0, scroll_y)),
            Scroll::Keep | Scroll::Reveal(_) => area,
        };
        // A floating bar paints over the last column. A solid bar takes its own
        // width from the viewport, so the tiles end before the bar. The scope
        // keeps the solid style from leaking to the caller's ui.
        let output = ui.scope(|ui| {
            ui.spacing_mut().scroll = scroll_style();
            theme::scroll_area_viewport(ui, area, |ui, viewport| {
                mouse.stop_roll(ui);
                // The inner width excludes the scrollbar, so the columns fit.
                // The edge leaves room for the outlines on every side.
                let metrics = self
                    .metrics
                    .stretched((ui.available_width() - 2.0 * EDGE).max(0.0));
                let content = metrics.content_size(self.item_count);
                let row_count = metrics.row_count(self.item_count);
                ui.set_min_size(content + Vec2::splat(2.0 * EDGE));
                let backdrop =
                    ui.interact(ui.clip_rect(), ui.id().with("grid-backdrop"), Sense::CLICK);
                empty_click = backdrop.secondary_clicked();
                let origin = ui.max_rect().min + Vec2::splat(EDGE);
                // The rows and columns count from the first tile, not the edge.
                let viewport = viewport.translate(-Vec2::splat(EDGE));
                if let Scroll::Reveal(position) = scroll
                    && metrics.columns > 0
                    && position < self.item_count
                {
                    let cell =
                        metrics.cell_rect(position / metrics.columns, position % metrics.columns);
                    // With its outline, so a revealed tile shows whole.
                    let rect = cell.translate(origin.to_vec2()).expand(EDGE);
                    ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
                }
                let cols = metrics.visible_cols(viewport);
                for row in metrics.visible_rows(viewport) {
                    if row >= row_count {
                        break;
                    }
                    for col in cols.clone() {
                        let index = row * metrics.columns + col;
                        if index >= self.item_count {
                            break;
                        }
                        let rect = metrics.cell_rect(row, col).translate(origin.to_vec2());
                        cell_ui(ui, rect, index);
                        painted += 1;
                    }
                }
            })
        });
        let output = output.inner;
        mouse.end(ui, &output.state);
        let info = ScrollInfo {
            offset: output.state.offset.y,
            content: output.content_size.y,
            view: output.inner_rect.height(),
        };

        (painted, empty_click, info)
    }

    /// Show the grid over `items` in display `order` and paint each tile.
    ///
    /// `order` holds item indices in display order, as [`items_in_order`]
    /// returns them. The scroll area keeps its own offset, so the user can
    /// scroll the grid. The function reports the clicked item, if a click landed
    /// on a tile.
    pub fn show_items(
        self,
        ui: &mut Ui,
        items: &[GridItem],
        order: &[usize],
        selection: &Selection,
    ) -> GridResponse {
        self.items_at(ui, Scroll::Keep, items, order, selection, None)
    }

    /// Like [`Self::show_items`], and push the item index of each painted
    /// tile into `painted`. The caller clears the vector first.
    ///
    /// `scroll` says whether to keep the offset, pin it, or reveal a tile.
    /// A reveal scrolls once, as far as needed; later frames keep the offset.
    pub fn show_items_collect(
        self,
        ui: &mut Ui,
        items: &[GridItem],
        order: &[usize],
        selection: &Selection,
        painted: &mut Vec<usize>,
        scroll: Scroll,
    ) -> GridResponse {
        self.items_at(ui, scroll, items, order, selection, Some(painted))
    }

    /// Show the grid over `items` at a pinned `scroll_y` in points.
    ///
    /// Use this when the caller owns the scroll position, as a benchmark does.
    pub fn show_items_at(
        self,
        ui: &mut Ui,
        scroll_y: f32,
        items: &[GridItem],
        order: &[usize],
        selection: &Selection,
    ) -> GridResponse {
        self.items_at(ui, Scroll::Pin(scroll_y), items, order, selection, None)
    }

    /// Paint the tiles. `scroll` says whether to keep, pin, or reveal.
    fn items_at(
        self,
        ui: &mut Ui,
        scroll: Scroll,
        items: &[GridItem],
        order: &[usize],
        selection: &Selection,
        mut painted_items: Option<&mut Vec<usize>>,
    ) -> GridResponse {
        let pressed_at = pressed_at(ui);
        let mut press = None;
        let mut click = None;
        let mut double_click = None;
        let mut secondary_click = None;
        let grid = Self {
            metrics: self.metrics,
            item_count: order.len(),
        };
        let (painted, empty_secondary_click, scroll_info) =
            grid.paint(ui, scroll, |ui, rect, position| {
                let Some(&index) = order.get(position) else {
                    return;
                };
                let Some(item) = items.get(index) else {
                    return;
                };
                if let Some(painted) = painted_items.as_deref_mut() {
                    painted.push(index);
                }
                let response = cell::show_cell(ui, rect, item, index, selection);
                let hit = || CellClick {
                    index,
                    position,
                    modifiers: ui.input(|input| input.modifiers),
                };
                if pressed_at.is_some_and(|at| rect.contains(at) && ui.clip_rect().contains(at)) {
                    press = Some(hit());
                }
                if response.clicked() {
                    click = Some(hit());
                }
                if response.double_clicked() {
                    double_click = Some(hit());
                }
                if response.secondary_clicked() {
                    secondary_click = Some(hit());
                }
            });
        GridResponse {
            painted,
            press,
            click,
            double_click,
            secondary_click,
            empty_secondary_click,
            scroll: scroll_info,
        }
    }
}

/// Where the primary button went down this frame, unless a menu or a dialog
/// lies over that place.
///
/// The place comes from the pointer and not from the tile response: the
/// response forgets a press that already moved too far for a click.
fn pressed_at(ui: &Ui) -> Option<Pos2> {
    let at = ui.input(|input| {
        let pointer = &input.pointer;
        pointer
            .button_pressed(PointerButton::Primary)
            .then(|| pointer.press_origin())
            .flatten()
    })?;
    let top = ui.ctx().layer_id_at(at);
    top.is_none_or(|layer| layer == ui.layer_id()).then_some(at)
}

/// Index of the first cell row or column that touches a coordinate.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a non-negative coordinate gives a non-negative index"
)]
fn index_floor(coord: f32, stride: f32) -> usize {
    (coord / stride).floor() as usize
}

/// One past the last cell row or column that touches a coordinate.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a non-negative coordinate gives a non-negative index"
)]
fn index_ceil(coord: f32, stride: f32) -> usize {
    (coord / stride).ceil() as usize
}
