//! Tests for the URL image wiring.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use image::{ImageFormat, RgbaImage};
use tarragon_canvas::{ImageSource, Item, ItemKind};
use tarragon_ui::canvas::SaveState;
use tarragon_ui::shell::Workspace;

use super::{NO_LINK_NOTICE, link_prefill};
use crate::app::preview_tests::Rig;
use crate::links::{LinkState, Links};

/// The bytes of a `width` by `height` PNG.
fn png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, image::Rgba([200, 40, 40, 255]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("the test PNG encodes");
    bytes
}

/// Point the app's link store at a fetch that never touches the network.
fn fake_links(
    rig: &mut Rig,
    fetch: impl Fn(&str) -> Result<Vec<u8>, String> + Send + Sync + 'static,
) {
    rig.app.canvas_links = Links::with_fetch(&rig.app.data_root, Arc::new(fetch));
}

/// Wait for the link's download to finish.
fn wait_link(rig: &mut Rig, url: &str) -> LinkState {
    for _ in 0..4000 {
        rig.app.take_canvas_link_results(&rig.ctx);
        let state = rig.app.canvas_links.state(url);
        // A canvas switch forgets the running state, so a missing state can
        // still belong to a download in flight.
        if matches!(state, LinkState::Ready(_) | LinkState::Failed(_)) {
            return state;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the download did not finish");
}

/// The item at `index`.
fn item(rig: &Rig, index: usize) -> &Item {
    &rig.app
        .canvas
        .as_ref()
        .expect("a canvas is open")
        .document
        .canvas()
        .items[index]
}

#[test]
fn a_pasted_link_lands_on_the_board_and_takes_its_aspect() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    fake_links(&mut rig, |_| Ok(png(300, 100)));
    let url = "https://example.com/a.png";
    let before = rig
        .app
        .canvas
        .as_ref()
        .expect("a canvas is open")
        .document
        .revision();

    rig.app.add_link(&rig.ctx, url, None);

    let placed = item(&rig, 0);
    let ItemKind::Image {
        source: ImageSource::Url { url: placed_url },
    } = &placed.kind
    else {
        panic!("the pasted item is a URL image");
    };
    assert_eq!(placed_url, url);
    assert_eq!(placed.transform.size, [240.0, 180.0]);
    // With no point given, the item centres on the visible board.
    assert!((placed.transform.pos[0] + 120.0).abs() < 0.5);
    assert!((placed.transform.pos[1] + 90.0).abs() < 0.5);
    assert_eq!(rig.app.canvas_selection, [0]);
    assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);
    let revision = rig
        .app
        .canvas
        .as_ref()
        .expect("a canvas is open")
        .document
        .revision();
    assert_eq!(revision, before + 1, "the paste is one edit");

    let LinkState::Ready(downloaded) = wait_link(&mut rig, url) else {
        panic!("the download did not finish");
    };
    assert!(downloaded.path.is_file());
    let fitted = item(&rig, 0);
    assert_eq!(fitted.transform.size, [240.0, 80.0]);
    // The centre stays where the paste put it.
    assert!((fitted.transform.pos[1] + 40.0).abs() < 0.5);
}

#[test]
fn a_failed_link_can_be_retried() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    fake_links(&mut rig, move |_| {
        if counter.fetch_add(1, Ordering::Relaxed) == 0 {
            Err("the server refused".to_owned())
        } else {
            Ok(png(2, 1))
        }
    });
    let url = "https://example.com/a.png";

    rig.app.add_link(&rig.ctx, url, None);
    let state = wait_link(&mut rig, url);
    assert!(matches!(state, LinkState::Failed(_)), "{state:?}");

    rig.app.retry_canvas_link(0);
    let state = wait_link(&mut rig, url);
    assert!(matches!(state, LinkState::Ready(_)), "{state:?}");
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(item(&rig, 0).transform.size, [240.0, 120.0]);
}

#[test]
fn a_downloaded_link_shows_after_a_reopen_without_the_network() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    fake_links(&mut rig, move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(png(2, 1))
    });
    let url = "https://example.com/a.png";
    rig.app.add_link(&rig.ctx, url, None);
    assert!(matches!(wait_link(&mut rig, url), LinkState::Ready(_)));

    let path = rig
        .app
        .canvas
        .as_ref()
        .expect("a canvas is open")
        .path
        .clone();
    assert!(rig.app.open_canvas(&rig.ctx, &path), "the canvas reopens");
    let ItemKind::Image {
        source: ImageSource::Url { url: reopened },
    } = &item(&rig, 0).kind
    else {
        panic!("the link survives the save");
    };
    assert_eq!(reopened, url);

    // The reopened canvas reads the cached file, not the network.
    rig.app.shell.set_workspace(Workspace::Canvases);
    rig.app.request_canvas_links(&rig.ctx);
    assert!(matches!(
        rig.app.canvas_links.state(url),
        LinkState::Ready(_)
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 1, "a cached link is offline");
}

#[test]
fn a_re_pasted_cached_link_takes_its_aspect_without_a_fetch() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    fake_links(&mut rig, move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(png(2, 1))
    });
    let url = "https://example.com/a.png";
    rig.app.add_link(&rig.ctx, url, None);
    assert!(matches!(wait_link(&mut rig, url), LinkState::Ready(_)));

    // A fresh state map, as after a restart, must still find the file.
    rig.app.canvas_links.forget_states();
    rig.app.add_link(&rig.ctx, url, None);

    let pasted = item(&rig, 1);
    assert_eq!(pasted.transform.size, [240.0, 120.0]);
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "a stored link is not fetched again"
    );
}

#[test]
fn a_download_that_lands_while_the_canvas_is_away_fits_on_reopen() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let first = rig
        .app
        .canvas
        .as_ref()
        .expect("a canvas is open")
        .path
        .clone();
    fake_links(&mut rig, |_| Ok(png(2, 1)));
    let url = "https://example.com/a.png";
    rig.app.add_link(&rig.ctx, url, None);

    // Another canvas opens while the download runs, so the landing download
    // finds no item of this link.
    let second = rig.app.canvas_store.create("Second").expect("create");
    assert!(rig.app.open_canvas(&rig.ctx, &second));
    assert!(matches!(wait_link(&mut rig, url), LinkState::Ready(_)));

    assert!(rig.app.open_canvas(&rig.ctx, &first));
    assert_eq!(item(&rig, 0).transform.size, [240.0, 120.0]);
}

#[test]
fn an_undo_and_redo_that_restore_the_placeholder_fit_again() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    fake_links(&mut rig, |_| Ok(png(2, 1)));
    let url = "https://example.com/a.png";
    rig.app.add_link(&rig.ctx, url, None);
    assert!(matches!(wait_link(&mut rig, url), LinkState::Ready(_)));
    assert_eq!(item(&rig, 0).transform.size, [240.0, 120.0]);

    // Undo drops the item; redo restores the snapshot from before the fit,
    // so the placeholder comes back at 240 x 180.
    rig.app.undo_canvas();
    assert_eq!(rig.app.canvas.as_ref().unwrap().document.canvas().items, []);
    rig.app.redo_canvas();
    assert_eq!(item(&rig, 0).transform.size, [240.0, 120.0]);
}

/// A minimal PSD header naming `width` by `height`.
fn psd(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"8BPS");
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    bytes.extend_from_slice(&[0; 6]);
    bytes.extend_from_slice(&3_u16.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&8_u16.to_be_bytes());
    bytes.extend_from_slice(&3_u16.to_be_bytes());
    bytes
}

#[test]
fn a_psd_link_takes_its_header_size() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    fake_links(&mut rig, |_| Ok(psd(300, 100)));
    let url = "https://example.com/art.psd";

    rig.app.add_link(&rig.ctx, url, None);
    let LinkState::Ready(downloaded) = wait_link(&mut rig, url) else {
        panic!("the download did not finish");
    };
    assert_eq!(downloaded.size, Some((300, 100)));
    assert_eq!(item(&rig, 0).transform.size, [240.0, 80.0]);
}

#[test]
fn a_transform_that_restores_the_placeholder_size_fits_again() {
    use tarragon_ui::canvas::ItemTransform;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    fake_links(&mut rig, |_| Ok(png(2, 1)));
    let url = "https://example.com/a.png";
    rig.app.add_link(&rig.ctx, url, None);
    assert!(matches!(wait_link(&mut rig, url), LinkState::Ready(_)));
    assert_eq!(item(&rig, 0).transform.size, [240.0, 120.0]);

    // A gesture released with the start size overwrites the fit; the end of
    // the gesture fits the placeholder again.
    let pos = item(&rig, 0).transform.pos;
    rig.app.apply_transform_items(vec![ItemTransform {
        item: 0,
        pos,
        size: [240.0, 180.0],
        rotation: 0.0,
    }]);
    assert_eq!(item(&rig, 0).transform.size, [240.0, 120.0]);
}

#[test]
fn a_paste_without_a_link_leaves_a_notice_and_no_item() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);

    rig.app
        .paste_clipboard_text(&rig.ctx, Some("just some words"), None);

    assert_eq!(rig.app.shell.canvas().notice(), Some(NO_LINK_NOTICE));
    let open = rig.app.canvas.as_ref().expect("a canvas is open");
    assert_eq!(open.document.canvas().items.len(), 0);
}

#[test]
fn an_empty_clipboard_paste_leaves_the_notice_too() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);

    rig.app.paste_clipboard_text(&rig.ctx, None, None);

    assert_eq!(rig.app.shell.canvas().notice(), Some(NO_LINK_NOTICE));
}

#[test]
fn a_pasted_link_centres_on_the_given_point() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    fake_links(&mut rig, |_| Err("offline".to_owned()));

    rig.app.paste_clipboard_text(
        &rig.ctx,
        Some("https://example.com/a.png"),
        Some([500.0, 300.0]),
    );

    // 240 by 180 centred on (500, 300).
    assert_eq!(item(&rig, 0).transform.pos, [380.0, 210.0]);
    assert_eq!(rig.app.shell.canvas().notice(), None);
}

#[test]
fn a_link_with_no_canvas_open_starts_one() {
    let mut rig = Rig::new(&[], &[], 1);
    fake_links(&mut rig, |_| Err("offline".to_owned()));
    assert!(rig.app.canvas.is_none());

    rig.app
        .add_link(&rig.ctx, "https://example.com/a.png", None);

    let open = rig.app.canvas.as_ref().expect("the link opened a canvas");
    assert_eq!(open.document.canvas().items.len(), 1);
}

#[test]
fn add_link_ignores_text_that_is_no_link() {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);

    rig.app.add_link(&rig.ctx, "ftp://example.com/a.png", None);

    let open = rig.app.canvas.as_ref().expect("a canvas is open");
    assert_eq!(open.document.canvas().items.len(), 0);
}

#[test]
fn the_link_dialog_takes_only_a_link_from_the_clipboard() {
    assert_eq!(
        link_prefill(Some(" https://example.com/a.png\n")),
        "https://example.com/a.png"
    );
    assert_eq!(link_prefill(Some("not a link")), "");
    assert_eq!(link_prefill(None), "");
}
