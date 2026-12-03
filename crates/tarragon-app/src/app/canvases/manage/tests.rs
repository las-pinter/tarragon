//! Canvas management through the app: the open canvas follows a rename, a
//! duplicate copies pending edits, and a delete closes the open canvas.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

use crate::app::preview_tests::Rig;
use crate::canvas::{CanvasStore, TrashOp};
use crate::fileops::FileOpError;

/// A trash stand-in that removes the files.
fn trash_removes(paths: &[PathBuf]) -> Vec<(PathBuf, FileOpError)> {
    for path in paths {
        std::fs::remove_file(path).expect("remove the canvas");
    }
    Vec::new()
}

/// A trash stand-in that refuses every file.
fn trash_refuses(paths: &[PathBuf]) -> Vec<(PathBuf, FileOpError)> {
    paths
        .iter()
        .map(|path| (path.clone(), FileOpError::NotAFile(path.clone())))
        .collect()
}

/// A rig whose store uses `trash` instead of the system Trash, with one
/// canvas created and open. Returns the canvas path.
fn rig_with_canvas(trash: TrashOp) -> (Rig, PathBuf) {
    let mut rig = Rig::new(&[], &[], 1);
    let data_root = rig
        .app
        .canvas_store
        .root()
        .parent()
        .expect("the managed folder has a parent")
        .to_path_buf();
    rig.app.canvas_store = CanvasStore::with_trash(data_root, Arc::clone(&rig.app.db), trash);
    rig.app.create_canvas(&rig.ctx);
    let path = open_path(&rig).expect("the canvas opens");
    (rig, path)
}

fn open_path(rig: &Rig) -> Option<PathBuf> {
    rig.app.canvas.as_ref().map(|open| open.path.clone())
}

/// Add one image item to the open canvas without saving it.
fn edit_open(rig: &mut Rig) {
    let open = rig.app.canvas.as_mut().expect("a canvas is open");
    open.document.edit(|canvas| {
        canvas.items.push(Item {
            transform: Transform::new([0.0, 0.0], [100.0, 80.0]),
            locked: false,
            kind: ItemKind::Image {
                source: ImageSource::Path {
                    path: "/refs/a.png".to_owned(),
                },
            },
        });
    });
    rig.app.mark_canvas_edit();
}

fn items_in(rig: &Rig, path: &Path) -> usize {
    rig.app
        .canvas_store
        .load(path)
        .expect("the canvas loads")
        .canvas()
        .items
        .len()
}

#[test]
fn a_renamed_open_canvas_stays_open_under_its_new_path_with_its_edits() {
    let (mut rig, path) = rig_with_canvas(trash_removes);
    edit_open(&mut rig);
    rig.app.rename_canvas(&rig.ctx, &path, "Harbor");
    let renamed = rig.app.canvas_store.root().join("Harbor.tcanvas");
    assert_eq!(open_path(&rig), Some(renamed.clone()));
    assert!(!path.exists(), "the old file is gone");
    assert_eq!(items_in(&rig, &renamed), 1, "the pending edit was written");
}

#[test]
fn a_duplicate_holds_the_pending_edits_and_the_original_stays_open() {
    let (mut rig, path) = rig_with_canvas(trash_removes);
    edit_open(&mut rig);
    rig.app.duplicate_canvas(&rig.ctx, &path);
    let stem = path.file_stem().expect("a stem").to_string_lossy();
    let copy = path.with_file_name(format!("{stem} copy.tcanvas"));
    assert_eq!(items_in(&rig, &copy), 1);
    assert_eq!(open_path(&rig), Some(path));
}

#[test]
fn deleting_the_open_canvas_closes_it() {
    let (mut rig, path) = rig_with_canvas(trash_removes);
    rig.app.delete_canvas(&path);
    assert_eq!(open_path(&rig), None);
    assert!(!path.exists());
    assert!(
        !rig.app.canvas_autosave.is_pending(),
        "no save brings it back"
    );
}

#[test]
fn a_refused_trash_keeps_the_open_canvas() {
    let (mut rig, path) = rig_with_canvas(trash_refuses);
    rig.app.delete_canvas(&path);
    assert_eq!(open_path(&rig), Some(path.clone()));
    assert!(path.exists());
}

#[test]
fn a_refused_rename_keeps_the_open_canvas_and_says_why() {
    let (mut rig, path) = rig_with_canvas(trash_removes);
    let taken = rig.app.canvas_store.root().join("Harbor.tcanvas");
    std::fs::write(&taken, b"other").expect("write the other canvas");
    rig.app.rename_canvas(&rig.ctx, &path, "Harbor");
    assert_eq!(open_path(&rig), Some(path.clone()));
    assert!(path.exists());
    assert_eq!(
        rig.app.shell.canvas().notice(),
        Some("Cannot rename the canvas")
    );
}
