//! Tests for the `.tcanvas` file.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{FORMAT_VERSION, is_temp_name, load, save, temp_path};
use crate::CanvasError;
use crate::model::{Canvas, Crop, ImageSource, Ink, Item, ItemKind, TextSize, Transform};

/// A fresh temp folder for one test, removed when the test ends.
///
/// The counter keeps tests apart when one process runs several of them, as
/// `cargo test` does. `nextest` gives each test its own process, so the
/// `run_tag` alone would appear to work there.
struct TempFolder(PathBuf);

impl TempFolder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tarragon-canvas-{}-{seq}",
            tarragon_core::testing::run_tag()
        ));
        std::fs::create_dir_all(&path).expect("create the temp folder");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        // A lock held by a failed test must not stop the cleanup.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(metadata) = std::fs::metadata(&self.0) {
                let mut perms = metadata.permissions();
                perms.set_mode(0o755);
                let _ = std::fs::set_permissions(&self.0, perms);
            }
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One item of every kind.
fn everything() -> Canvas {
    let transform = Transform {
        pos: [1.0, 2.0],
        size: [30.0, 40.0],
        rotation: 0.5,
        flip_h: true,
        flip_v: false,
        crop: Some(Crop {
            x: 0.1,
            y: 0.2,
            width: 0.5,
            height: 0.6,
        }),
    };
    let ink = Ink {
        rgba: [200, 100, 50, 255],
    };
    let item = |locked, kind| Item {
        transform,
        locked,
        kind,
    };
    Canvas {
        items: vec![
            item(
                false,
                ItemKind::Image {
                    source: ImageSource::Path {
                        path: "/pics/a.psd".to_owned(),
                    },
                },
            ),
            item(
                true,
                ItemKind::Image {
                    source: ImageSource::Url {
                        url: "https://example.com/a.png".to_owned(),
                    },
                },
            ),
            item(
                false,
                ItemKind::Text {
                    text: "title".to_owned(),
                    size: TextSize::L,
                    ink,
                },
            ),
            item(
                false,
                ItemKind::Sticky {
                    text: "note".to_owned(),
                    ink,
                },
            ),
            item(
                false,
                ItemKind::Stroke {
                    ink,
                    width: 3.0,
                    points: vec![[0.0, 0.0], [4.0, 5.0], [8.0, 6.0]],
                },
            ),
            item(
                false,
                ItemKind::Arrow {
                    ink,
                    width: 2.0,
                    from: [0.0, 0.0],
                    to: [10.0, 10.0],
                },
            ),
            item(
                false,
                ItemKind::Line {
                    ink,
                    width: 1.0,
                    from: [1.0, 1.0],
                    to: [2.0, 2.0],
                },
            ),
            item(false, ItemKind::Rect { ink, width: 1.5 }),
        ],
    }
}

#[test]
fn every_item_kind_round_trips() {
    let dir = TempFolder::new();
    let path = dir.path().join("board.tcanvas");
    let canvas = everything();
    save(&canvas, &path).expect("save the canvas");
    let loaded = load(&path).expect("load the canvas");
    assert_eq!(loaded, canvas);
}

#[test]
fn the_saved_file_names_the_format_and_the_item_kinds() {
    let dir = TempFolder::new();
    let path = dir.path().join("board.tcanvas");
    save(&everything(), &path).expect("save the canvas");
    let bytes = std::fs::read(&path).expect("read the file");
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("parse the JSON");
    assert_eq!(value["format"].as_u64(), Some(1));
    let items = value["items"].as_array().expect("the items");
    let kinds: Vec<&str> = items
        .iter()
        .map(|item| item["kind"]["kind"].as_str().expect("an item kind"))
        .collect();
    assert_eq!(
        kinds,
        [
            "image", "image", "text", "sticky", "stroke", "arrow", "line", "rect"
        ]
    );
    let sources: Vec<&str> = items[0..2]
        .iter()
        .map(|item| {
            item["kind"]["source"]["kind"]
                .as_str()
                .expect("a source kind")
        })
        .collect();
    assert_eq!(sources, ["path", "url"]);
}

#[test]
fn a_non_finite_number_is_refused_and_the_old_file_stays() {
    let dir = TempFolder::new();
    let path = dir.path().join("board.tcanvas");
    let old = everything();
    save(&old, &path).expect("save the old canvas");
    let bytes = std::fs::read(&path).expect("read the old file");

    let mut bad = old.clone();
    bad.items[0].transform.rotation = f32::NAN;
    let error = save(&bad, &path).expect_err("a non-finite number is refused");
    assert!(
        matches!(error, CanvasError::NonFinite { index: 0 }),
        "{error:?}"
    );
    assert_eq!(
        std::fs::read(&path).expect("read the old file"),
        bytes,
        "the old file changed"
    );
}

#[test]
fn a_newer_format_is_refused_and_the_file_is_unchanged() {
    let dir = TempFolder::new();
    let path = dir.path().join("future.tcanvas");
    let text = r#"{"format":2,"items":[]}"#;
    std::fs::write(&path, text).expect("write the fixture");
    let error = load(&path).expect_err("a newer format is refused");
    assert!(
        matches!(
            error,
            CanvasError::NewerFormat {
                found: 2,
                supported: FORMAT_VERSION
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("read the file"),
        text,
        "the refused file changed"
    );
}

#[test]
fn a_failed_rename_removes_the_temp_file() {
    let dir = TempFolder::new();
    let path = dir.path().join("board.tcanvas");
    std::fs::create_dir(&path).expect("the destination is a folder");
    let error = save(&Canvas::default(), &path).expect_err("a rename onto a folder fails");
    assert!(matches!(error, CanvasError::Io { .. }), "{error:?}");
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .expect("read the folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".tcanvas-tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
}

#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_old_file() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempFolder::new();
    let path = dir.path().join("board.tcanvas");
    let old = everything();
    save(&old, &path).expect("save the old canvas");
    let bytes = std::fs::read(&path).expect("read the old file");

    let mut perms = std::fs::metadata(dir.path())
        .expect("read the folder")
        .permissions();
    perms.set_mode(0o555);
    std::fs::set_permissions(dir.path(), perms).expect("lock the folder");

    let mut changed = old.clone();
    changed.items.clear();
    let result = save(&changed, &path);

    assert!(result.is_err(), "a read-only folder accepted a save");
    assert_eq!(
        std::fs::read(&path).expect("read the old file"),
        bytes,
        "the old file changed"
    );
}

#[test]
fn a_temp_name_is_recognized_and_other_names_are_not() {
    assert!(is_temp_name(".tcanvas-tmp-123-4"));
    assert!(!is_temp_name(".tcanvas-tmp-board"));
    assert!(!is_temp_name(".tcanvas-tmp-123"));
    assert!(!is_temp_name("board.tcanvas"));
    assert!(!is_temp_name(".tcanvas-tmp-1-x"));
    assert!(!is_temp_name(""));
}

#[test]
fn a_temp_path_sits_beside_the_canvas() {
    let folder = Path::new("art");
    let canvas = folder.join("board.tcanvas");
    let first = temp_path(&canvas);
    assert_eq!(first.parent(), Some(folder));
    let name = first.file_name().and_then(|n| n.to_str()).expect("a name");
    assert!(is_temp_name(name));
    assert_ne!(temp_path(&canvas), first);
}
