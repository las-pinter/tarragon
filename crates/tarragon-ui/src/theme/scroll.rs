//! Scroll bars: a solid bar whose handle stands out from its track.

use egui::{Rect, ScrollArea, Ui};

use crate::tokens;

/// The widget fills that give a scroll bar a handle that stands out.
///
/// egui paints the handle with the `bg_fill` of the inactive, hovered, or
/// active widget fills, and the track with `extreme_bg_color`. The base theme
/// gives both the tertiary fill, so the handle merges into the track as one
/// flat line. The raised fill lifts the idle handle. The muted mark gives it a
/// brighter step while the pointer is on it or drags it.
fn scroll_handle_fills(ui: &mut Ui) {
    let widgets = &mut ui.style_mut().visuals.widgets;
    widgets.inactive.bg_fill = tokens::SURFACE_HIGHLIGHT;
    widgets.hovered.bg_fill = tokens::TEXT_MUTED;
    widgets.active.bg_fill = tokens::TEXT_MUTED;
}

/// Give `ui` the theme's widget fills back, so a widget in the content keeps
/// its normal color inside a scroll area.
fn restore_widget_fills(ui: &mut Ui, base: egui::style::Widgets) {
    ui.style_mut().visuals.widgets = base;
}

/// Show `area` in `ui` with a scroll handle that stands out from its track.
pub(crate) fn scroll_area<R>(
    ui: &mut Ui,
    area: ScrollArea,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    ui.scope(|ui| {
        let base = ui.visuals().widgets.clone();
        scroll_handle_fills(ui);
        area.show(ui, |content| {
            restore_widget_fills(content, base);
            add(content)
        })
    })
    .inner
}

/// [`scroll_area`] for a scroll area that lays its contents out from the
/// viewport rect.
pub(crate) fn scroll_area_viewport<R>(
    ui: &mut Ui,
    area: ScrollArea,
    add: impl FnOnce(&mut Ui, Rect) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    ui.scope(|ui| {
        let base = ui.visuals().widgets.clone();
        scroll_handle_fills(ui);
        area.show_viewport(ui, |content, viewport| {
            restore_widget_fills(content, base);
            add(content, viewport)
        })
    })
    .inner
}

/// [`scroll_area`] for a list of fixed-height rows shown by range.
pub(crate) fn scroll_area_rows<R>(
    ui: &mut Ui,
    area: ScrollArea,
    row_height: f32,
    total_rows: usize,
    add: impl FnOnce(&mut Ui, std::ops::Range<usize>) -> R,
) -> egui::scroll_area::ScrollAreaOutput<R> {
    ui.scope(|ui| {
        let base = ui.visuals().widgets.clone();
        scroll_handle_fills(ui);
        area.show_rows(ui, row_height, total_rows, |content, range| {
            restore_widget_fills(content, base);
            add(content, range)
        })
    })
    .inner
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use egui::{Color32, Context};

    use super::*;
    use crate::test_support;
    use crate::theme::apply_theme;

    /// The rect fills of the measured frame, after one warm-up frame sizes the
    /// scroll area.
    fn measured_fills(ctx: &Context, show: impl Fn(&mut Ui)) -> Vec<Color32> {
        ctx.run_ui(test_support::input(300.0, vec![]), |ui| show(ui))
            .drop_without_applying_deltas();
        let output = ctx.run_ui(test_support::input(300.0, vec![]), |ui| show(ui));
        let fills = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Rect(rect) => Some(rect.fill),
                _ => None,
            })
            .collect();
        output.drop_without_applying_deltas();
        fills
    }

    /// A vertical area that overflows a short view.
    fn short_area() -> ScrollArea {
        egui::ScrollArea::vertical()
            .max_height(80.0)
            .auto_shrink([false, false])
    }

    #[test]
    fn a_scroll_handle_stands_out_from_its_track() {
        let ctx = test_support::context();
        apply_theme(&ctx);
        let content_fill = Cell::new(None);
        let fills = measured_fills(&ctx, |ui| {
            scroll_area(ui, short_area(), |ui| {
                content_fill.set(Some(ui.visuals().widgets.inactive.bg_fill));
                for _ in 0..40 {
                    ui.label("row");
                }
            });
        });

        assert!(
            fills.contains(&tokens::SURFACE_HIGHLIGHT),
            "the handle does not use the raised step: {fills:?}"
        );
        assert!(
            fills.contains(&tokens::BG_TERTIARY),
            "the track does not use the tertiary fill: {fills:?}"
        );
        assert_eq!(
            content_fill.get(),
            Some(tokens::BG_TERTIARY),
            "the content kept the lifted handle fill"
        );
    }

    #[test]
    fn a_viewport_scroll_area_lifts_the_handle_too() {
        let ctx = test_support::context();
        apply_theme(&ctx);
        let content_fill = Cell::new(None);
        let fills = measured_fills(&ctx, |ui| {
            scroll_area_viewport(ui, short_area(), |ui, _viewport| {
                content_fill.set(Some(ui.visuals().widgets.inactive.bg_fill));
                for _ in 0..40 {
                    ui.label("row");
                }
            });
        });

        assert!(
            fills.contains(&tokens::SURFACE_HIGHLIGHT),
            "the handle does not use the raised step: {fills:?}"
        );
        assert_eq!(
            content_fill.get(),
            Some(tokens::BG_TERTIARY),
            "the content kept the lifted handle fill"
        );
    }

    #[test]
    fn a_rows_scroll_area_lifts_the_handle_too() {
        let ctx = test_support::context();
        apply_theme(&ctx);
        let content_fill = Cell::new(None);
        let fills = measured_fills(&ctx, |ui| {
            scroll_area_rows(ui, short_area(), 20.0, 40, |ui, _range| {
                content_fill.set(Some(ui.visuals().widgets.inactive.bg_fill));
            });
        });

        assert!(
            fills.contains(&tokens::SURFACE_HIGHLIGHT),
            "the handle does not use the raised step: {fills:?}"
        );
        assert_eq!(
            content_fill.get(),
            Some(tokens::BG_TERTIARY),
            "the content kept the lifted handle fill"
        );
    }
}
