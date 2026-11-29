//! Tests for the Canvases workspace in the shell.

use super::keys::{frame, prefs_values};
use super::*;
use crate::canvas::{CanvasEvent, CanvasRow, SaveState};
use crate::shell::Workspace;
use crate::test_support;
use std::path::PathBuf;

/// Every painted text with its rect for one frame of `shell`.
fn painted(ctx: &Context, shell: &mut Shell) -> Vec<(String, Rect)> {
    fn collect(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                out.push((text.galley.job.text.clone(), text.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let output = ctx.run_ui(input(), |ui| shell.show(ui));
    let mut out = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut out);
    }
    output.drop_without_applying_deltas();
    out
}

/// The centre of the painted `want` text.
fn text_center(ctx: &Context, shell: &mut Shell, want: &str) -> Pos2 {
    painted(ctx, shell)
        .into_iter()
        .find(|(text, _)| text == want)
        .unwrap_or_else(|| panic!("no {want:?} painted"))
        .1
        .center()
}

fn row(name: &str) -> CanvasRow {
    CanvasRow::new(
        PathBuf::from("/canvases").join(format!("{name}.tcanvas")),
        name.to_owned(),
        false,
    )
}

#[test]
fn the_switch_moves_between_the_workspaces_and_the_dock_stays() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.toggle_log();
    let layout = shell.layout_json();

    let at = text_center(&ctx, &mut shell, "Canvases");
    frame(&ctx, &mut shell, test_support::click(at));
    assert_eq!(shell.workspace(), Workspace::Canvases);
    assert!(shell.log_visible(), "the dock keeps the Log panel");
    assert_eq!(shell.layout_json(), layout);

    let at = text_center(&ctx, &mut shell, "Gallery");
    frame(&ctx, &mut shell, test_support::click(at));
    assert_eq!(shell.workspace(), Workspace::Gallery);
    assert!(shell.log_visible());
    assert_eq!(shell.layout_json(), layout);
}

#[test]
fn the_search_field_leaves_the_canvases_view() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    let gallery_texts: Vec<String> = painted(&ctx, &mut shell)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(gallery_texts.iter().any(|text| text == "Search file names"));

    shell.set_workspace(Workspace::Canvases);
    let canvas_texts: Vec<String> = painted(&ctx, &mut shell)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(!canvas_texts.iter().any(|text| text == "Search file names"));
}

#[test]
fn a_list_row_opens_its_canvas_and_the_save_mark_shows() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    shell
        .canvas_mut()
        .set_rows(vec![row("Board"), row("Story")]);
    shell.canvas_mut().set_save_state(SaveState::Saved);
    // The overlays are Areas, and an Area paints from its second frame.
    draw(&ctx, &mut shell);

    let texts: Vec<String> = painted(&ctx, &mut shell)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(texts.iter().any(|text| text == "Saved"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "Story"), "{texts:?}");

    let at = text_center(&ctx, &mut shell, "Story");
    frame(&ctx, &mut shell, test_support::click(at));
    assert_eq!(
        shell.take_canvas_events(),
        [CanvasEvent::Open(PathBuf::from("/canvases/Story.tcanvas"))]
    );
}

#[test]
fn no_save_mark_shows_without_an_open_canvas() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    draw(&ctx, &mut shell);
    let texts: Vec<String> = painted(&ctx, &mut shell)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(!texts.iter().any(|text| text == "Saved"), "{texts:?}");
}

#[test]
fn a_window_over_the_canvas_takes_the_board_shortcuts() {
    let ctx = Context::default();
    apply_theme(&ctx);
    let mut shell = Shell::new();
    shell.set_workspace(Workspace::Canvases);
    frame(&ctx, &mut shell, vec![]);
    assert!(!shell.canvas().keys_blocked(), "the board holds the keys");

    shell.prefs_mut().open(prefs_values(), "1.4 GB".to_owned());
    frame(&ctx, &mut shell, vec![]);
    assert!(shell.canvas().keys_blocked(), "the window owns the keys");

    frame(&ctx, &mut shell, vec![]);
}
