//! Tests for the top bar.

use std::path::PathBuf;
use std::time::Duration;

use egui::{Context, Event, Id, Modifiers, PointerButton, Pos2};

use super::canvas_buttons::{EXPORT_BUTTON_HEIGHT, LINK_TEXT};
use super::*;
use crate::canvas::SaveState;
use crate::gallery::SEARCH_DEBOUNCE;
use crate::grid::GridItem;
use crate::shell::MenuEvent;
use crate::shell::tests::{draw, input, painted_text};
use crate::theme::apply_theme;

/// The 1400 by 900 screen that the shell tests use, with `events`.
fn screen(events: Vec<Event>) -> egui::RawInput {
    let mut input = input();
    input.events = events;
    input
}

/// The centre of the widget with `id`, from the last frame.
fn centre(ctx: &Context, id: Id) -> Pos2 {
    ctx.read_response(id)
        .expect("the widget registered a response")
        .rect
        .center()
}

/// A primary press and release at `pos`.
fn click(pos: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

/// Draw one frame with `events`.
fn frame(ctx: &Context, shell: &mut Shell, events: Vec<Event>) {
    ctx.run_ui(screen(events), |ui| shell.show(ui))
        .drop_without_applying_deltas();
}

#[test]
fn the_bar_paints_the_logo_the_wordmark_the_menus_and_the_search_hint() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let text = painted_text(&output);
    for label in ["Tarragon", "File", "View", "Settings"] {
        assert!(text.contains(&label.to_owned()), "{label} is not painted");
    }
    assert!(
        text.contains(&SEARCH_HINT.to_owned()),
        "the search hint is not painted: {text:?}"
    );
    assert!(
        text.contains(&SHORTCUT_HINT.to_owned()),
        "the shortcut chip is not painted: {text:?}"
    );
    // The logo is the coral square of the redesign, 22 points with a 5 point
    // radius.
    let logo = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Rect(rect) if rect.fill == tokens::CORAL_BRIGHT => Some(rect.rect),
            _ => None,
        });
    let logo = logo.expect("the coral logo is not painted");
    assert!(
        (logo.width() - LOGO_SIZE).abs() < 0.5 && (logo.height() - LOGO_SIZE).abs() < 0.5,
        "the logo is {logo:?}"
    );
    output.drop_without_applying_deltas();
}

#[test]
fn the_log_button_toggles_the_log_panel() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    assert!(!shell.log_visible(), "the log starts hidden");
    let log = centre(&ctx, Id::new(("tarragon-icon-button", "Show log")));

    frame(&ctx, &mut shell, click(log));

    assert!(shell.log_visible(), "the log button shows the panel");
}

#[test]
fn the_settings_button_opens_preferences() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let settings = centre(&ctx, Id::new(("tarragon-icon-button", "Settings")));

    frame(&ctx, &mut shell, click(settings));

    assert_eq!(shell.take_menu_events(), vec![MenuEvent::OpenPreferences]);
}

#[test]
fn the_search_field_takes_the_text_and_the_delay() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let field = Id::new(SEARCH_ID);
    let pos = centre(&ctx, field);
    frame(&ctx, &mut shell, click(pos));
    assert!(ctx.memory(|memory| memory.has_focus(field)), "no focus");

    frame(&ctx, &mut shell, vec![Event::Text("a".to_owned())]);

    assert_eq!(shell.gallery_mut().search_mut().as_str(), "a");
    // The typed text is painted where the hint stood.
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    assert!(painted_text(&output).contains(&"a".to_owned()));
    output.drop_without_applying_deltas();
}

/// Whether the last frame painted the coral ring around the point `inside`.
fn ring_around(output: &egui::FullOutput, inside: Pos2) -> bool {
    let ring = egui::Stroke::new(tokens::FOCUS_RING_WIDTH, tokens::CORAL_STRONG);
    output.shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::Shape::Rect(rect)
            if rect.stroke == ring && rect.rect.contains(inside))
    })
}

#[test]
fn a_focused_search_field_paints_the_coral_ring() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let pos = centre(&ctx, Id::new(SEARCH_ID));
    let idle = ctx.run_ui(input(), |ui| shell.show(ui));
    assert!(!ring_around(&idle, pos), "the ring shows without focus");
    idle.drop_without_applying_deltas();
    frame(&ctx, &mut shell, click(pos));
    let focused = ctx.run_ui(input(), |ui| shell.show(ui));
    assert!(
        ring_around(&focused, pos),
        "no ring around the focused field"
    );
    focused.drop_without_applying_deltas();
}

#[test]
fn typing_in_the_field_narrows_the_gallery_after_the_quiet_window() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    let folder = PathBuf::from("/images");
    shell.set_folder(Some(folder.clone()));
    shell.set_items(
        ["a.png", "b.png"]
            .into_iter()
            .map(|name| GridItem::new(folder.join(name), 1, None))
            .collect(),
    );
    draw(&ctx, &mut shell);
    let pos = centre(&ctx, Id::new(SEARCH_ID));
    frame(&ctx, &mut shell, click(pos));

    frame(&ctx, &mut shell, vec![Event::Text("b".to_owned())]);
    assert_eq!(shell.gallery_mut().visible_len(), 2, "the filter waits");

    std::thread::sleep(SEARCH_DEBOUNCE + Duration::from_millis(20));
    frame(&ctx, &mut shell, vec![]);

    assert_eq!(
        shell.gallery_mut().visible_len(),
        1,
        "the field armed the search and the timer applied it"
    );
}

#[test]
fn the_menu_buttons_keep_the_gap_of_the_design() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let rect = |label: &str| {
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Text(shape) if shape.galley.job.text == label => {
                    Some(shape.visual_bounding_rect())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label} is not painted"))
    };
    let (file, view, settings) = (rect("File"), rect("View"), rect("Settings"));
    output.drop_without_applying_deltas();
    // Two paddings and the gap sit between two neighbouring labels.
    let want = 2.0 * MENU_PAD.x + MENU_GAP;
    assert!(
        (view.min.x - file.max.x - want).abs() < 1.0,
        "File and View are {} apart",
        view.min.x - file.max.x
    );
    assert!(
        (settings.min.x - view.max.x - want).abs() < 1.0,
        "View and Settings are {} apart",
        settings.min.x - view.max.x
    );
}

#[test]
fn a_narrow_window_leaves_out_the_field_without_panicking() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    let mut texts = Vec::new();
    for _ in 0..2 {
        let mut narrow = input();
        narrow.screen_rect = Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(360.0, 400.0),
        ));
        let output = ctx.run_ui(narrow, |ui| shell.show(ui));
        texts = painted_text(&output);
        output.drop_without_applying_deltas();
    }
    assert!(
        !texts.contains(&SEARCH_HINT.to_owned()),
        "the field is left out: {texts:?}"
    );
    assert!(texts.contains(&"Tarragon".to_owned()), "{texts:?}");
    // The icon buttons go too, so nothing overlaps the menus.
    for label in ["Show log", "Settings"] {
        assert!(
            ctx.read_response(Id::new(("tarragon-icon-button", label)))
                .is_none(),
            "{label} still draws in a narrow window"
        );
    }
}

#[test]
fn a_focus_request_in_a_narrow_window_is_dropped() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    let mut narrow = input();
    narrow.screen_rect = Some(egui::Rect::from_min_size(
        Pos2::ZERO,
        egui::vec2(360.0, 400.0),
    ));
    shell.gallery.focus_search();
    ctx.run_ui(narrow, |ui| shell.show(ui))
        .drop_without_applying_deltas();
    frame(&ctx, &mut shell, Vec::new());
    frame(&ctx, &mut shell, Vec::new());
    assert!(
        !ctx.memory(|m| m.has_focus(Id::new(SEARCH_ID))),
        "the field took focus from a request made while it was hidden"
    );
}

#[test]
fn the_bar_keeps_the_gaps_of_the_design() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    draw(&ctx, &mut shell);
    // The menu scope keeps the bar's own spacing, so the gap between the two
    // icon buttons is the extra-small step and not two points more.
    let log = centre(&ctx, Id::new(("tarragon-icon-button", "Show log")));
    let settings = centre(&ctx, Id::new(("tarragon-icon-button", "Settings")));
    let gap = settings.x - log.x - widgets::ICON_BUTTON_SIZE;
    assert!(
        (gap - tokens::SPACING_XS).abs() < 1.0,
        "the icon buttons are {gap} apart"
    );
}

#[test]
fn the_bar_sits_on_the_panel_fill_with_one_row() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let bar = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Rect(rect)
                if rect.fill == tokens::BG_SECONDARY && rect.rect.width() > 1000.0 =>
            {
                Some(rect.rect)
            }
            _ => None,
        });
    output.drop_without_applying_deltas();
    let bar = bar.expect("the bar fill is not painted");
    // The bar is the field plus the room above and below it.
    let want = SEARCH_HEIGHT + 2.0 * BAR_PAD_Y;
    assert!(
        (bar.height() - want).abs() < 0.5,
        "the bar is {} tall, want {want}",
        bar.height()
    );
    // The logo, the wordmark, the menus, the field, and the buttons share it.
    assert!(bar.width() > 1300.0, "the bar is {} wide", bar.width());
    assert_eq!(bar.min, Pos2::ZERO);
}

/// The painted colour and rect of the `label` text, from the last frame.
fn text_look(output: &egui::FullOutput, label: &str) -> Option<(egui::Color32, egui::Rect)> {
    output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Text(shape) if shape.galley.job.text == label => {
                Some((shape.fallback_color, shape.visual_bounding_rect()))
            }
            _ => None,
        })
}

/// The rect of the `label` text, from the last frame.
fn text_rect(output: &egui::FullOutput, label: &str) -> egui::Rect {
    text_look(output, label).map_or_else(|| panic!("{label} is not painted"), |(_, rect)| rect)
}

/// Whether a filled rect of `fill` sits under `rect`.
fn lifted(output: &egui::FullOutput, fill: egui::Color32, rect: egui::Rect) -> bool {
    output.shapes.iter().any(|clipped| match &clipped.shape {
        egui::epaint::Shape::Rect(shape) => shape.fill == fill && shape.rect.contains_rect(rect),
        _ => false,
    })
}

#[test]
fn the_workspace_tabs_light_up_under_the_pointer() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let canvases = text_rect(&output, "Canvases");
    let gallery = text_rect(&output, "Gallery");
    output.drop_without_applying_deltas();

    // egui settles a hover over a few frames.
    let mut look = None;
    for _ in 0..3 {
        let output = ctx.run_ui(screen(vec![Event::PointerMoved(canvases.center())]), |ui| {
            shell.show(ui);
        });
        look = Some((
            lifted(&output, tokens::SURFACE_HOVER, canvases),
            lifted(&output, tokens::SURFACE_HIGHLIGHT, gallery),
            text_look(&output, "Canvases").is_some_and(|(color, _)| color == tokens::TEXT_PRIMARY),
        ));
        output.drop_without_applying_deltas();
    }
    assert_eq!(
        look,
        Some((true, true, true)),
        "the hovered tab lifts its surface and label, and the selected tab keeps its fill"
    );
}

#[test]
fn a_focused_workspace_tab_shows_a_ring() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    ctx.memory_mut(|memory| memory.request_focus(Id::new(("workspace-tab", "Canvases"))));

    let mut ringed = false;
    for _ in 0..3 {
        let output = ctx.run_ui(input(), |ui| shell.show(ui));
        ringed = output.shapes.iter().any(|clipped| match &clipped.shape {
            egui::epaint::Shape::Rect(rect) => rect.stroke.color == tokens::CORAL_STRONG,
            _ => false,
        });
        output.drop_without_applying_deltas();
    }
    assert!(ringed, "the focused tab shows its ring");
}

#[test]
fn a_workspace_tab_click_switches_the_view() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let canvases = text_rect(&output, "Canvases").center();
    output.drop_without_applying_deltas();

    frame(&ctx, &mut shell, click(canvases));
    assert_eq!(shell.workspace(), Workspace::Canvases);
}

/// The painted colour of the `File` label and whether a raised fill sits
/// under it, after the pointer rests at `pointer`.
fn file_menu_look(pointer: Option<Pos2>) -> (egui::Color32, bool) {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let events = || pointer.map(Event::PointerMoved).into_iter().collect();
    // egui paints a hover from the response of the frame before, so the
    // last of a few frames shows it.
    let mut look = None;
    for _ in 0..3 {
        let output = ctx.run_ui(screen(events()), |ui| shell.show(ui));
        let (color, rect) = text_look(&output, "File").expect("File is not painted");
        let lit = lifted(&output, tokens::SURFACE_HIGHLIGHT, rect);
        look = Some((color, lit));
        output.drop_without_applying_deltas();
    }
    look.expect("three frames ran")
}

#[test]
fn the_canvases_bar_paints_the_export_button_and_the_gallery_does_not() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    shell.canvas_mut().set_save_state(SaveState::Saved);
    draw(&ctx, &mut shell);
    let canvases = ctx.run_ui(input(), |ui| shell.show(ui));
    assert!(
        painted_text(&canvases).contains(&"Export PNG".to_owned()),
        "the Canvases bar has no export button"
    );
    canvases.drop_without_applying_deltas();

    shell.set_workspace(Workspace::Gallery);
    draw(&ctx, &mut shell);
    let gallery = ctx.run_ui(input(), |ui| shell.show(ui));
    assert!(
        !painted_text(&gallery).contains(&"Export PNG".to_owned()),
        "the Gallery bar shows an export button"
    );
    gallery.drop_without_applying_deltas();
}

#[test]
fn the_export_button_takes_the_designs_raised_look_and_height() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    shell.canvas_mut().set_save_state(SaveState::Saved);
    draw(&ctx, &mut shell);
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let text = text_rect(&output, "Export PNG");
    let button = output
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::epaint::Shape::Rect(shape)
                if shape.fill == tokens::SURFACE_HOVER && shape.rect.contains_rect(text) =>
            {
                Some(shape.rect)
            }
            _ => None,
        })
        .expect("the export button has the raised fill at rest");
    assert!(
        (button.height() - EXPORT_BUTTON_HEIGHT).abs() <= 0.5,
        "the export button stands {} points, not {EXPORT_BUTTON_HEIGHT}",
        button.height()
    );
    output.drop_without_applying_deltas();
}

#[test]
fn the_export_menu_reports_the_chosen_scale() {
    use crate::shell::CanvasExportScale;

    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    shell.canvas_mut().set_save_state(SaveState::Saved);
    draw(&ctx, &mut shell);
    let first = ctx.run_ui(input(), |ui| shell.show(ui));
    let button = text_rect(&first, "Export PNG").center();
    first.drop_without_applying_deltas();

    // The click opens the menu; the next frame paints it.
    frame(&ctx, &mut shell, click(button));
    let opened = ctx.run_ui(input(), |ui| shell.show(ui));
    let text = painted_text(&opened);
    for label in ["1×", "2×", "4×"] {
        assert!(
            text.contains(&label.to_owned()),
            "{label} is not painted: {text:?}"
        );
    }
    let scale = text_rect(&opened, "2×").center();
    opened.drop_without_applying_deltas();

    frame(&ctx, &mut shell, click(scale));

    assert_eq!(
        shell.take_menu_events(),
        vec![MenuEvent::ExportCanvas(CanvasExportScale::Two)]
    );
}

#[test]
fn a_menu_button_lights_up_under_the_pointer() {
    assert_eq!(file_menu_look(None), (tokens::TEXT_TERTIARY, false));
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let centre = text_rect(&output, "File").center();
    output.drop_without_applying_deltas();
    assert_eq!(file_menu_look(Some(centre)), (tokens::TEXT_PRIMARY, true));
}

#[test]
fn the_canvases_bar_hides_export_while_no_canvas_is_open() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    draw(&ctx, &mut shell);

    let output = ctx.run_ui(input(), |ui| shell.show(ui));

    assert!(
        !painted_text(&output).contains(&"Export PNG".to_owned()),
        "Export shows with nothing to export"
    );
    output.drop_without_applying_deltas();
}

#[test]
fn the_canvases_bar_shows_the_link_button_even_with_no_canvas() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    draw(&ctx, &mut shell);

    let output = ctx.run_ui(input(), |ui| shell.show(ui));

    assert!(
        painted_text(&output).contains(&LINK_TEXT.to_owned()),
        "the Canvases bar has no link button"
    );
    output.drop_without_applying_deltas();
}

#[test]
fn the_gallery_bar_has_no_link_button() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    draw(&ctx, &mut shell);

    let output = ctx.run_ui(input(), |ui| shell.show(ui));

    assert!(
        !painted_text(&output).contains(&LINK_TEXT.to_owned()),
        "the Gallery bar shows a link button"
    );
    output.drop_without_applying_deltas();
}

#[test]
fn the_link_button_asks_for_a_link_at_the_visible_centre() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    shell.canvas_mut().set_save_state(SaveState::Saved);
    draw(&ctx, &mut shell);
    let first = ctx.run_ui(input(), |ui| shell.show(ui));
    let button = text_rect(&first, LINK_TEXT).center();
    first.drop_without_applying_deltas();

    frame(&ctx, &mut shell, click(button));

    assert_eq!(
        shell.take_canvas_events(),
        vec![crate::canvas::CanvasEvent::AskLink { at: None }]
    );
}
