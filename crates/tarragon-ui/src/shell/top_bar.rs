//! The top bar: the logo, the menus, the search field, and the icon buttons.

use std::sync::Arc;
use std::time::Instant;

use egui::epaint::{PathShape, PathStroke};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Galley, Id, Layout,
    Margin, Popup, Pos2, RichText, Sense, TextEdit, Ui, Vec2, vec2,
};

use super::prefs::{CanvasExportScale, MenuEvent};
use super::{Shell, Workspace};
use crate::canvas::SaveState;
use crate::fonts;
use crate::theme::points;
use crate::tokens;
use crate::widgets::{self, Icon};

/// The height of the top bar, in points: the search field and the bar padding.
pub(super) const TOP_BAR_HEIGHT: f32 = SEARCH_HEIGHT + 2.0 * BAR_PAD_Y;
/// The side padding of the bar, in points.
pub(super) const BAR_PAD_X: i8 = 16;
/// The room above and below the search field, in points, as the design shows
/// it. It only sizes the bar: the panel has no vertical margin and centres the
/// row in that height.
const BAR_PAD_Y: f32 = 10.0;
/// The letter spacing of the wordmark, in em, as the redesign gives it.
const WORDMARK_SPACING_EM: f32 = -0.01;
/// The room between the logo and the wordmark, in points.
const LOGO_GAP: f32 = 10.0;
/// The gap between two menu buttons, in points, as the design shows it.
pub(super) const MENU_GAP: f32 = 2.0;
/// The room the Canvases export button needs, in points.
const EXPORT_BUTTON_WIDTH: f32 = 96.0;
/// The padding of the export button, in points: the page's 12-point side
/// padding, and the vertical padding that centres the label in its height.
const EXPORT_BUTTON_PAD: Vec2 = Vec2::new(12.0, 7.0);
/// The height of the export button, in points, as the design page draws it.
const EXPORT_BUTTON_HEIGHT: f32 = 32.0;
/// The side and vertical padding of a menu button, in points.
pub(super) const MENU_PAD: Vec2 = Vec2::new(10.0, 6.0);
/// The logo square, in points.
const LOGO_SIZE: f32 = 22.0;
/// The logo corner radius, in points, as the redesign draws it.
const LOGO_RADIUS: u8 = 5;
/// The widest the search field grows, in points.
const SEARCH_MAX_WIDTH: f32 = 560.0;
/// The least width of the search field, in points.
const SEARCH_MIN_WIDTH: f32 = 160.0;
/// The height of the search field, in points.
const SEARCH_HEIGHT: f32 = 36.0;
/// The search field side padding, in points.
const SEARCH_PAD_X: f32 = 12.0;
/// The painted size of the search mark, in points.
const SEARCH_ICON: f32 = 16.0;
/// The room between the search mark, the text, and the hint chip, in points.
const SEARCH_GAP: f32 = 8.0;
/// The hint chip padding on each axis, in points.
const CHIP_PAD: Vec2 = Vec2::new(6.0, 2.0);
/// The id of the search field, so a shortcut can focus it by name.
pub(crate) const SEARCH_ID: &str = "tarragon-gallery-search";
/// The hint text of the search field. The text filter matches file names only,
/// so the hint names no other field.
const SEARCH_HINT: &str = "Search file names";
/// The shortcut chip of the search field.
const SHORTCUT_HINT: &str = "Ctrl K";

impl Shell {
    /// Draw the row of the top bar, inside the panel that the shell draws.
    ///
    /// The search field drives the gallery search, and the two icon buttons
    /// toggle the Log panel and open Preferences.
    pub(super) fn top_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            logo(ui);
            ui.add_space(LOGO_GAP);
            wordmark(ui);
            ui.add_space(tokens::SPACING_L);
            self.menus(ui, ctx);
            ui.add_space(tokens::SPACING_L);
            if let Some(workspace) = workspace_switch(ui, self.workspace) {
                self.set_workspace(workspace);
                // The Canvases overlays are Areas and paint from the next frame.
                ctx.request_repaint();
            }
            ui.add_space(tokens::SPACING_L);
            self.search_row(ui);
        });
    }

    /// Draw the search field between the menus and the icon buttons.
    ///
    /// A window too narrow to hold the field leaves it out, and one too narrow
    /// for the icons leaves them out too, so nothing overlaps the menus.
    fn search_row(&mut self, ui: &mut Ui) {
        let buttons = 2.0 * widgets::ICON_BUTTON_SIZE + tokens::SPACING_XS;
        let export = if self.workspace == Workspace::Canvases {
            EXPORT_BUTTON_WIDTH + tokens::SPACING_XS
        } else {
            0.0
        };
        let room = (ui.available_width() - buttons - export - tokens::SPACING_L).max(0.0);
        if self.workspace == Workspace::Canvases {
            // The board fills the room; the save mark sits with the icons.
            ui.add_space(room);
        } else if room < SEARCH_MIN_WIDTH {
            // A hidden field cannot take focus, so a shortcut pressed now must
            // not steal the keys once the window grows.
            self.gallery.drop_search_focus_request();
            ui.add_space(room);
        } else {
            let width = room.min(SEARCH_MAX_WIDTH);
            // The field keeps the middle of the room that is left, as the
            // design centers it.
            ui.add_space((room - width) / 2.0);
            self.search_field(ui, width);
        }
        if ui.available_width() < buttons + export {
            return;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Export needs an open canvas.
            if self.workspace == Workspace::Canvases && self.canvas.save_state() != SaveState::None
            {
                export_menu(ui, &mut self.menu_events);
                ui.add_space(tokens::SPACING_XS);
            }
            if widgets::icon_button(ui, Icon::Settings, false).clicked() {
                self.menu_events.push(MenuEvent::OpenPreferences);
            }
            ui.add_space(tokens::SPACING_XS);
            if widgets::icon_button(ui, Icon::Log, self.log_visible()).clicked() {
                self.toggle_log();
            }
            if self.workspace == Workspace::Canvases
                && let Some(label) = self.canvas.save_state().label()
            {
                ui.add_space(tokens::SPACING_L);
                save_mark(ui, self.canvas.save_state(), label);
            }
        });
    }

    /// Draw the search field: the search mark, the editable text, and the
    /// shortcut chip.
    fn search_field(&mut self, ui: &mut Ui, width: f32) {
        let chip_text = chip_galley(ui);
        let chip = chip_size(&chip_text);
        let frame = Frame::new()
            .fill(tokens::BG_TERTIARY)
            .corner_radius(CornerRadius::same(tokens::RADIUS_L))
            .inner_margin(Margin::symmetric(points(SEARCH_PAD_X), 0));
        let now = Instant::now();
        // The field sizes its parts from the width it was given, so the bar's
        // buttons keep their places. A width that cannot hold the pad keeps a
        // content width of zero rather than a negative one.
        let text_width =
            (width - 2.0 * SEARCH_PAD_X - SEARCH_ICON - 2.0 * SEARCH_GAP - chip.x).max(0.0);
        let response = frame.show(ui, |ui| {
            ui.set_min_size(vec2((width - 2.0 * SEARCH_PAD_X).max(0.0), SEARCH_HEIGHT));
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = SEARCH_GAP;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(SEARCH_ICON), Sense::hover());
                widgets::paint_icon(ui.painter(), rect, Icon::Search, tokens::TEXT_SECONDARY);
                let output = TextEdit::singleline(self.gallery.search_mut())
                    .id(Id::new(SEARCH_ID))
                    .hint_text(SEARCH_HINT)
                    .text_color(tokens::TEXT_PRIMARY)
                    .frame(Frame::NONE)
                    .margin(Margin::ZERO)
                    .desired_width(text_width)
                    .show(ui);
                let (focused, changed) = (output.response.has_focus(), output.response.changed());
                self.gallery.apply_search_focus(ui, output);
                hint_chip(ui, chip_text);
                (focused, changed)
            })
            .inner
        });
        let (focused, changed) = response.inner;
        if focused {
            ui.painter().rect_stroke(
                response.response.rect,
                CornerRadius::same(tokens::RADIUS_L),
                egui::Stroke::new(tokens::FOCUS_RING_WIDTH, tokens::CORAL_STRONG),
                egui::StrokeKind::Inside,
            );
        }
        if changed {
            // The gallery asks for the wake frame again on every pass.
            self.gallery.arm_search(now);
        }
    }
}

/// Draw the logo mark: a coral square with a dark leaf, as the redesign shows.
fn logo(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(LOGO_SIZE), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(LOGO_RADIUS), tokens::CORAL_BRIGHT);
    // The two bezier halves of the leaf, sampled and closed.
    let at = |x: f32, y: f32| rect.min + vec2(x, y);
    let mut path = cubic(at(6.0, 16.0), at(8.0, 9.0), at(12.0, 6.0), at(16.0, 6.0));
    path.extend(cubic(
        at(16.0, 6.0),
        at(16.0, 10.0),
        at(13.0, 15.0),
        at(6.0, 16.0),
    ));
    painter.add(egui::Shape::Path(PathShape {
        points: path,
        closed: true,
        fill: tokens::BG_PRIMARY,
        stroke: PathStroke::NONE,
    }));
}

/// The points of one cubic bezier, without its start point.
fn cubic(from: Pos2, first: Pos2, second: Pos2, to: Pos2) -> Vec<Pos2> {
    const STEPS: u8 = 10;
    (1..=STEPS)
        .map(|step| {
            let t = f32::from(step) / f32::from(STEPS);
            let left = 1.0 - t;
            let weights = [
                left * left * left,
                3.0 * left * left * t,
                3.0 * left * t * t,
                t * t * t,
            ];
            Pos2::new(
                weights[0] * from.x
                    + weights[1] * first.x
                    + weights[2] * second.x
                    + weights[3] * to.x,
                weights[0] * from.y
                    + weights[1] * first.y
                    + weights[2] * second.y
                    + weights[3] * to.y,
            )
        })
        .collect()
}

/// Draw the product name in the bold face at the title size.
fn wordmark(ui: &mut Ui) {
    ui.label(
        RichText::new(super::PRODUCT_NAME)
            .size(tokens::SIZE_TITLE)
            .family(FontFamily::Name(fonts::BOLD_FAMILY.into()))
            .color(tokens::TEXT_PRIMARY)
            .extra_letter_spacing(WORDMARK_SPACING_EM * tokens::SIZE_TITLE),
    );
}

/// Draw one menu button and the menu that opens from it.
///
/// A menu button has no fill at rest and light grey text, as the redesign top
/// bar shows it. The page gives no hover state; under the pointer, or while
/// its menu is open, the button takes the raised fill and the primary text,
/// because the hover step alone is too close to the bar to see. The gap
/// between two buttons comes from the row that draws them.
pub(super) fn menu(ui: &mut Ui, label: &str, menus: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        style_menu_button(
            ui,
            (Color32::TRANSPARENT, tokens::TEXT_TERTIARY),
            (tokens::SURFACE_HIGHLIGHT, tokens::TEXT_PRIMARY),
            None,
        );
        ui.spacing_mut().button_padding = MENU_PAD;
        ui.menu_button(RichText::new(label).size(tokens::SIZE_BODY), |ui| {
            // The rows meet, as in the other menus.
            ui.spacing_mut().item_spacing.y = 0.0;
            menus(ui);
        });
    });
}

/// The widget states of a top-bar menu button: `rest` and `hover` give the
/// fill and the text colour of each pair, and `corner` the radius when the
/// button needs the design page's pill look.
fn style_menu_button(
    ui: &mut Ui,
    rest: (Color32, Color32),
    hover: (Color32, Color32),
    corner: Option<u8>,
) {
    // The text colour comes from the widget state, not one fixed colour.
    ui.visuals_mut().override_text_color = None;
    let widgets = &mut ui.style_mut().visuals.widgets;
    for state in [&mut widgets.inactive, &mut widgets.noninteractive] {
        state.weak_bg_fill = rest.0;
        state.fg_stroke.color = rest.1;
        if let Some(radius) = corner {
            state.corner_radius = CornerRadius::same(radius);
        }
    }
    for state in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
        state.weak_bg_fill = hover.0;
        state.fg_stroke.color = hover.1;
        if let Some(radius) = corner {
            state.corner_radius = CornerRadius::same(radius);
        }
    }
    // egui lights an open menu button only inside its own menu bar, so the
    // rest look takes the open look while this button's menu shows. The
    // button takes the next automatic id, and its popup derives from it.
    if Popup::is_id_open(ui.ctx(), ui.next_auto_id().with("popup")) {
        let widgets = &mut ui.style_mut().visuals.widgets;
        widgets.inactive = widgets.open;
    }
}

/// The Canvases "Export PNG" button and its three scale choices.
///
/// The button takes the raised fill, the 32-point height, and the side padding
/// the design page draws, and the same open look and meeting rows as the
/// menus.
fn export_menu(ui: &mut Ui, events: &mut Vec<MenuEvent>) {
    ui.scope(|ui| {
        style_menu_button(
            ui,
            (tokens::SURFACE_HOVER, tokens::TEXT_PRIMARY),
            (tokens::SURFACE_HIGHLIGHT, tokens::TEXT_PRIMARY),
            Some(tokens::RADIUS_L),
        );
        ui.spacing_mut().button_padding = EXPORT_BUTTON_PAD;
        ui.spacing_mut().interact_size.y = EXPORT_BUTTON_HEIGHT;
        ui.menu_button(RichText::new("Export PNG").size(tokens::SIZE_BODY), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (label, scale) in [
                ("1×", CanvasExportScale::One),
                ("2×", CanvasExportScale::Two),
                ("4×", CanvasExportScale::Four),
            ] {
                if ui.button(label).clicked() {
                    events.push(MenuEvent::ExportCanvas(scale));
                    ui.close();
                }
            }
        });
    });
}

/// A one-line hint chip in the search field, around the laid-out `galley`.
fn hint_chip(ui: &mut Ui, galley: Arc<Galley>) {
    let (rect, _) = ui.allocate_exact_size(chip_size(&galley), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(tokens::RADIUS_S),
        tokens::SURFACE_HOVER,
    );
    painter.galley(rect.min + CHIP_PAD, galley, tokens::TEXT_TERTIARY);
}

/// The shortcut hint, laid out once per frame for both the size and the paint.
fn chip_galley(ui: &Ui) -> Arc<Galley> {
    ui.painter().layout_no_wrap(
        SHORTCUT_HINT.to_owned(),
        FontId::monospace(tokens::SIZE_CAPTION),
        tokens::TEXT_TERTIARY,
    )
}

/// The size of the hint chip around `galley`, in points.
fn chip_size(galley: &Galley) -> Vec2 {
    galley.size() + 2.0 * CHIP_PAD
}

#[cfg(test)]
mod tests;

/// Draw the Gallery and Canvases switch. Returns the workspace the user picked.
fn workspace_switch(ui: &mut Ui, current: Workspace) -> Option<Workspace> {
    let mut picked = None;
    Frame::new()
        .fill(tokens::BG_TERTIARY)
        .corner_radius(CornerRadius::same(tokens::RADIUS_L))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal_centered(|ui| {
                // The rest is transparent here, unlike the `widgets` buttons:
                // the switch sits on the bar's own fill.
                for workspace in [Workspace::Gallery, Workspace::Canvases] {
                    let selected = workspace == current;
                    // The placeholder colour lets one galley paint in the
                    // state's ink through the painter's fallback.
                    let galley = ui.painter().layout_no_wrap(
                        workspace.label().to_owned(),
                        FontId::proportional(tokens::SIZE_BODY),
                        Color32::PLACEHOLDER,
                    );
                    let pad = ui.spacing().button_padding.x;
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(galley.size().x + 2.0 * pad, 26.0),
                        Sense::hover(),
                    );
                    let response = ui
                        .interact(
                            rect,
                            Id::new(("workspace-tab", workspace.label())),
                            Sense::click(),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Button,
                            ui.is_enabled(),
                            selected,
                            workspace.label(),
                        )
                    });
                    let focused = response.has_focus();
                    let lit = selected || response.hovered() || focused;
                    let fill = if selected {
                        tokens::SURFACE_HIGHLIGHT
                    } else if lit {
                        tokens::SURFACE_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };
                    let paint_color = if lit {
                        tokens::TEXT_PRIMARY
                    } else {
                        tokens::TEXT_TERTIARY
                    };
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(tokens::RADIUS_M), fill);
                    if focused {
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(tokens::RADIUS_M),
                            egui::Stroke::new(tokens::FOCUS_RING_WIDTH, tokens::CORAL_STRONG),
                            egui::StrokeKind::Inside,
                        );
                    }
                    ui.painter()
                        .galley(rect.center() - galley.size() / 2.0, galley, paint_color);
                    if response.clicked() {
                        picked = Some(workspace);
                    }
                }
            });
        });
    picked
}

/// Draw the save mark: a colored dot and the state text.
///
/// The caller draws it in a right-to-left row, so the text comes first and the
/// dot lands on its left.
fn save_mark(ui: &mut Ui, state: SaveState, label: &str) {
    let color = match state {
        SaveState::Saved => tokens::BADGE_FG_SAGE,
        SaveState::Unsaved => tokens::AMBER_ACCENT,
        SaveState::Saving | SaveState::None => tokens::TEXT_SECONDARY,
    };
    ui.label(
        RichText::new(label)
            .size(tokens::SIZE_CAPTION)
            .color(tokens::TEXT_SECONDARY),
    );
    ui.add_space(tokens::SPACING_XS);
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.0, color);
}
