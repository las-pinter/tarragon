//! Tests for the update bar inside the shell.

use super::{UpdateEvent, UpdateNotice};
use crate::shell::Workspace;
use crate::{Shell, test_support};
use egui::epaint::Shape;
use egui::{Context, Event, Rect};

fn collect(shape: &Shape, found: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, found)),
        Shape::Text(t) => {
            let rect = t.galley.rect.translate(t.pos.to_vec2());
            found.push((t.galley.job.text.clone(), rect));
        }
        _ => {}
    }
}

fn frame(ctx: &Context, shell: &mut Shell, events: Vec<Event>) -> Vec<(String, Rect)> {
    let output = ctx.run_ui(test_support::input(1200.0, events), |ui| shell.show(ui));
    let mut found = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut found);
    }
    output.drop_without_applying_deltas();
    found
}

/// A shell that shows `notice`.
fn telling(notice: UpdateNotice) -> (Context, Shell) {
    let ctx = test_support::context();
    let mut shell = Shell::new();
    shell.set_update_notice(Some(notice));
    frame(&ctx, &mut shell, vec![]);
    (ctx, shell)
}

fn find<'a>(texts: &'a [(String, Rect)], want: &str) -> Option<&'a Rect> {
    texts
        .iter()
        .find_map(|(text, rect)| (text == want).then_some(rect))
}

fn click(ctx: &Context, shell: &mut Shell, want: &str) {
    let texts = frame(ctx, shell, vec![]);
    let at = find(&texts, want).unwrap_or_else(|| panic!("no text {want:?} in {texts:?}"));
    frame(ctx, shell, test_support::click(at.center()));
}

fn available(installs: bool) -> UpdateNotice {
    UpdateNotice::Available {
        version: "1.2.3".to_owned(),
        installs,
    }
}

#[test]
fn each_notice_offers_its_own_action() {
    let ready = UpdateNotice::Ready {
        version: "1.2.3".to_owned(),
    };
    let failed = UpdateNotice::Failed {
        reason: "no room".to_owned(),
    };
    let cases = [
        (
            available(true),
            "Tarragon 1.2.3 is available.",
            "Update",
            UpdateEvent::Install,
        ),
        (
            available(false),
            "Tarragon 1.2.3 is available.",
            "Open download page",
            UpdateEvent::OpenPage,
        ),
        (
            ready,
            "Tarragon 1.2.3 is installed. It runs from the next start.",
            "Restart now",
            UpdateEvent::Restart,
        ),
        (
            failed,
            "The update failed: no room",
            "Try again",
            UpdateEvent::Install,
        ),
    ];
    for (notice, text, button, event) in cases {
        let (ctx, mut shell) = telling(notice);
        let texts = frame(&ctx, &mut shell, vec![]);
        assert!(find(&texts, text).is_some(), "{text}: {texts:?}");
        click(&ctx, &mut shell, button);
        assert_eq!(shell.take_update_events(), vec![event], "{button}");
    }
}

#[test]
fn a_copy_that_cannot_update_itself_shows_no_update_button() {
    let (ctx, mut shell) = telling(available(false));
    assert!(find(&frame(&ctx, &mut shell, vec![]), "Update").is_none());
}

#[test]
fn later_hides_the_bar_and_does_nothing_else() {
    let (ctx, mut shell) = telling(available(true));
    click(&ctx, &mut shell, "Later");
    assert_eq!(shell.update_notice(), None);
    assert_eq!(shell.take_update_events(), vec![]);
    let texts = frame(&ctx, &mut shell, vec![]);
    assert!(find(&texts, "Tarragon 1.2.3 is available.").is_none());
}

#[test]
fn a_running_download_shows_its_share_and_no_button() {
    let (ctx, mut shell) = telling(UpdateNotice::Working {
        version: "1.2.3".to_owned(),
        percent: Some(42),
    });
    let texts = frame(&ctx, &mut shell, vec![]);
    assert!(find(&texts, "Installing Tarragon 1.2.3... 42%").is_some());
    for button in ["Update", "Later", "Restart now", "Try again"] {
        assert!(find(&texts, button).is_none(), "{button}");
    }
}

#[test]
fn the_bar_shows_in_the_canvases_view_too() {
    let (ctx, mut shell) = telling(available(true));
    shell.set_workspace(Workspace::Canvases);
    click(&ctx, &mut shell, "Update");
    assert_eq!(shell.take_update_events(), vec![UpdateEvent::Install]);
}

#[test]
fn a_long_reason_leaves_the_buttons_on_the_screen() {
    let (ctx, mut shell) = telling(UpdateNotice::Failed {
        reason: "very long ".repeat(60),
    });
    let texts = frame(&ctx, &mut shell, vec![]);
    for button in ["Try again", "Later"] {
        let rect = find(&texts, button).expect(button);
        assert!(rect.left() > 0.0 && rect.right() < 1200.0, "{rect:?}");
    }
    click(&ctx, &mut shell, "Try again");
    assert_eq!(shell.take_update_events(), vec![UpdateEvent::Install]);
}
