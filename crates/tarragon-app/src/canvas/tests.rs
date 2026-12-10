//! Tests for the canvas store.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use tarragon_canvas::{Canvas, Document, is_temp_name};
use tarragon_core::path_key::path_key;
use tarragon_core::testing::run_tag;
use tarragon_db::Database;

use super::files::{copy_atomic, sweep_temps};
use super::{
    CANVAS_DIRNAME, CanvasStore, EXTERNAL_BACKUP_KEY, EXTERNAL_KEY, STALE_TEMP_AGE, StoreError,
    TrashOp,
};
use crate::fileops::FileOpError;

/// A temp data root with its own database and a cleanup on drop.
struct TempRoot {
    path: PathBuf,
    db: Arc<Database>,
}

impl TempRoot {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "trg-canvas-store-{}-{}",
            run_tag(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).expect("create the temp root");
        let db = Database::open(path.join("tarragon.db")).expect("open the database");
        db.initialize().expect("initialize the database");
        Self {
            path,
            db: Arc::new(db),
        }
    }

    fn store(&self) -> CanvasStore {
        CanvasStore::new(&self.path, Arc::clone(&self.db))
    }

    fn store_with_trash(&self, trash: TrashOp) -> CanvasStore {
        CanvasStore::with_trash(&self.path, Arc::clone(&self.db), trash)
    }

    fn external_text(&self) -> Option<String> {
        self.db
            .setting(EXTERNAL_KEY)
            .expect("read the settings key")
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A trash stand-in that deletes the files it is given.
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

#[test]
fn a_new_canvas_is_listed_in_the_managed_folder() {
    let root = TempRoot::new();
    let store = root.store();
    let path = store.create("Moodboard").expect("create the canvas");
    assert_eq!(path, store.root().join("Moodboard.tcanvas"));
    assert!(path.is_file());
    assert_eq!(store.root(), root.path.join(CANVAS_DIRNAME));

    let entries = store.list().expect("list the canvases");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Moodboard");
    assert_eq!(entries[0].path, path);
    assert!(!entries[0].external);
    assert!(!entries[0].missing);

    let document = store.load(&path).expect("load the canvas");
    assert_eq!(document.canvas().items.len(), 0);
}

#[test]
fn a_taken_name_is_refused() {
    let root = TempRoot::new();
    let store = root.store();
    store.create("Moodboard").expect("create the canvas");
    let error = store.create("Moodboard").expect_err("the name is taken");
    assert!(matches!(error, StoreError::NameTaken(_)));
}

#[test]
fn a_name_that_cannot_be_a_file_stem_is_refused() {
    let root = TempRoot::new();
    let store = root.store();
    for name in [
        "",
        " ",
        " a",
        "a ",
        "a/b",
        "a\\b",
        ".",
        "..",
        "a.",
        "C:evil",
        "a:b",
        "a<b",
        "a|b",
        "a?b",
        "a*b",
        "a\"b",
        ".hidden",
        ".tcanvas-tmp-board",
    ] {
        let error = store.create(name).expect_err(name);
        assert!(
            matches!(error, StoreError::InvalidName { .. }),
            "{name:?} gave {error:?}"
        );
    }
    let long = "a".repeat(300);
    let error = store.create(&long).expect_err("the name is too long");
    assert!(matches!(error, StoreError::InvalidName { .. }));
}

#[test]
fn rename_moves_the_file_and_keeps_its_folder() {
    let root = TempRoot::new();
    let store = root.store();
    let path = store.create("First").expect("create the canvas");
    let renamed = store.rename(&path, "Second").expect("rename the canvas");
    assert_eq!(renamed, store.root().join("Second.tcanvas"));
    assert!(!path.exists());
    assert!(renamed.is_file());

    let names: Vec<String> = store
        .list()
        .expect("list the canvases")
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["Second"]);
}

#[test]
fn rename_refuses_a_name_another_canvas_holds() {
    let root = TempRoot::new();
    let store = root.store();
    let first = store.create("First").expect("create the canvas");
    store.create("Second").expect("create the second canvas");
    let error = store
        .rename(&first, "Second")
        .expect_err("the name is taken");
    assert!(matches!(error, StoreError::NameTaken(_)));
    assert!(first.is_file());
}

#[test]
fn duplicate_copies_the_file_beside_it() {
    let root = TempRoot::new();
    let store = root.store();
    let path = store.create("Board").expect("create the canvas");

    let copy = store.duplicate(&path).expect("duplicate the canvas");
    assert_eq!(copy, store.root().join("Board copy.tcanvas"));
    assert_eq!(
        std::fs::read(&copy).expect("read the copy"),
        std::fs::read(&path).expect("read the original")
    );

    let second = store.duplicate(&path).expect("duplicate again");
    assert_eq!(second, store.root().join("Board copy 2.tcanvas"));
    assert!(second.is_file());

    // A managed canvas never joins the external list.
    assert!(root.external_text().is_none());
}

#[test]
fn delete_trashes_the_canvas_and_leaves_images_alone() {
    let root = TempRoot::new();
    let store = root.store_with_trash(trash_removes);
    let path = store.create("Board").expect("create the canvas");
    let picture = root.path.join("picture.png");
    std::fs::write(&picture, b"pixels").expect("write the picture");

    store.delete(&path).expect("delete the canvas");
    assert!(!path.exists());
    assert!(picture.is_file(), "the image must survive a canvas delete");
    assert_eq!(store.list().expect("list the canvases").len(), 0);
}

#[test]
fn a_refused_trash_keeps_the_canvas() {
    let root = TempRoot::new();
    let store = root.store_with_trash(trash_refuses);
    let path = store.create("Board").expect("create the canvas");

    let error = store.delete(&path).expect_err("the trash refuses");
    assert!(matches!(error, StoreError::Trash { .. }));
    assert!(path.is_file());
    assert_eq!(store.list().expect("list the canvases").len(), 1);
}

#[test]
fn an_external_canvas_is_listed_and_stays_when_missing() {
    let root = TempRoot::new();
    let store = root.store();
    let elsewhere = root.path.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("make the external folder");
    let external = elsewhere.join("Story.tcanvas");
    store
        .save(&Document::new(Canvas::default()), &external)
        .expect("save the external canvas");

    let stored: Vec<String> =
        serde_json::from_str(&root.external_text().expect("the external key is stored"))
            .expect("parse the external list");
    assert_eq!(stored, [path_key(&external)]);
    assert!(!store.is_managed(&external));

    let entries = store.list().expect("list the canvases");
    assert_eq!(entries.len(), 1);
    assert!(entries[0].external);
    assert!(!entries[0].missing);
    assert_eq!(entries[0].path, external);

    std::fs::remove_file(&external).expect("remove the external canvas");
    let entries = store.list().expect("list the canvases");
    assert_eq!(entries.len(), 1);
    assert!(entries[0].external);
    assert!(entries[0].missing);
    assert_eq!(entries[0].path, external);

    let error = store.load(&external).expect_err("the file is gone");
    assert!(matches!(error, StoreError::Canvas(_)));
}

#[test]
fn loading_an_external_canvas_remembers_it() {
    let root = TempRoot::new();
    let store = root.store();
    let elsewhere = root.path.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("make the external folder");
    let external = elsewhere.join("Story.tcanvas");
    tarragon_canvas::save(&Canvas::default(), &external).expect("write the canvas");

    store.load(&external).expect("load the external canvas");
    let entries = store.list().expect("list the canvases");
    assert_eq!(entries.len(), 1);
    assert!(entries[0].external);
    assert_eq!(entries[0].path, external);

    // Loading it again keeps one entry.
    store
        .load(&external)
        .expect("load the external canvas again");
    assert_eq!(store.list().expect("list the canvases").len(), 1);
}

#[test]
fn loading_an_external_canvas_sweeps_no_temp_beside_it() {
    let root = TempRoot::new();
    let store = root.store();
    let elsewhere = root.path.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("make the external folder");
    let external = elsewhere.join("Story.tcanvas");
    tarragon_canvas::save(&Canvas::default(), &external).expect("write the canvas");
    let stale = elsewhere.join(".tcanvas-tmp-1-1");
    let file = std::fs::File::create(&stale).expect("write the temp");
    file.set_modified(SystemTime::now() - 10 * STALE_TEMP_AGE)
        .expect("age the temp");

    store.load(&external).expect("load the external canvas");
    assert!(
        stale.is_file(),
        "a folder the app does not own is not swept"
    );
}

#[test]
fn loading_a_managed_canvas_sweeps_its_folder() {
    let root = TempRoot::new();
    let store = root.store();
    let managed = store.create("Board").expect("create the canvas");
    let stale = root.path.join(CANVAS_DIRNAME).join(".tcanvas-tmp-2-2");
    let file = std::fs::File::create(&stale).expect("write the temp");
    file.set_modified(SystemTime::now() - 10 * STALE_TEMP_AGE)
        .expect("age the temp");

    store.load(&managed).expect("load the managed canvas");
    assert!(!stale.exists(), "the managed folder is swept");
}

#[test]
fn deleting_an_external_canvas_forgets_it() {
    let root = TempRoot::new();
    let store = root.store_with_trash(trash_removes);
    let elsewhere = root.path.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("make the external folder");
    let external = elsewhere.join("Story.tcanvas");
    store
        .save(&Document::new(Canvas::default()), &external)
        .expect("save the external canvas");

    store.delete(&external).expect("delete the external canvas");
    assert_eq!(store.list().expect("list the canvases").len(), 0);
    assert_eq!(
        root.external_text().expect("the external key is stored"),
        "[]"
    );
}

#[test]
fn renaming_an_external_canvas_keeps_it_on_the_list() {
    let root = TempRoot::new();
    let store = root.store();
    let elsewhere = root.path.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("make the external folder");
    let external = elsewhere.join("Story.tcanvas");
    store
        .save(&Document::new(Canvas::default()), &external)
        .expect("save the external canvas");

    let renamed = store
        .rename(&external, "Storyboard")
        .expect("rename the external canvas");
    assert_eq!(renamed, elsewhere.join("Storyboard.tcanvas"));
    let entries = store.list().expect("list the canvases");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, renamed);
    assert!(entries[0].external);
}

#[test]
fn a_corrupt_external_list_reads_as_empty_and_is_kept() {
    let root = TempRoot::new();
    let store = root.store();
    root.db
        .set_setting(EXTERNAL_KEY, "not a list")
        .expect("write the bad value");
    assert_eq!(store.list().expect("list the canvases").len(), 0);
    assert_eq!(
        root.db
            .setting(EXTERNAL_BACKUP_KEY)
            .expect("read the backup key"),
        Some("not a list".to_owned())
    );
}

#[test]
fn a_managed_path_is_never_remembered_as_external() {
    let root = TempRoot::new();
    let store = root.store();
    let inner = store.root().join("Board.tcanvas");
    assert!(!store.remember(&inner).expect("remember the path"));
    assert!(root.external_text().is_none());
}

#[test]
fn a_path_is_remembered_once_only() {
    let root = TempRoot::new();
    let store = root.store();
    let external = root.path.join("Story.tcanvas");
    assert!(store.remember(&external).expect("remember the path"));
    assert!(store.remember(&external).expect("remember the path again"));
    assert_eq!(
        root.external_text().expect("the external key is stored"),
        format!(r#"["{}"]"#, path_key(&external))
    );
}

#[test]
fn only_canvas_files_in_the_managed_folder_are_listed() {
    let root = TempRoot::new();
    let store = root.store();
    store.create("Board").expect("create the canvas");
    std::fs::write(store.root().join("notes.txt"), b"not a canvas").expect("write a stray file");
    std::fs::create_dir_all(store.root().join("folder.tcanvas")).expect("make a folder");
    let entries = store.list().expect("list the canvases");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Board");
}

#[test]
fn the_entry_name_is_the_file_stem() {
    let root = TempRoot::new();
    let store = root.store();
    let path = store.create("a b c").expect("create the canvas");
    let entries = store.list().expect("list the canvases");
    assert_eq!(entries[0].name, "a b c");
    assert_eq!(entries[0].path, path);
}

#[test]
fn a_duplicate_leaves_no_temp_file() {
    let root = TempRoot::new();
    let store = root.store();
    let path = store.create("Board").expect("create the canvas");
    store.duplicate(&path).expect("duplicate the canvas");
    let temps = std::fs::read_dir(store.root())
        .expect("read the managed folder")
        .flatten()
        .filter(|entry| is_temp_name(&entry.file_name().to_string_lossy()))
        .count();
    assert_eq!(temps, 0);
}

#[test]
fn a_stale_temp_is_swept_and_a_fresh_one_is_kept() {
    let root = TempRoot::new();
    let folder = root.path.join(CANVAS_DIRNAME);
    std::fs::create_dir_all(&folder).expect("make the managed folder");
    let temp = folder.join(".tcanvas-tmp-1-1");
    std::fs::write(&temp, b"half a save").expect("write the temp");

    sweep_temps(&folder, SystemTime::now());
    assert!(temp.is_file(), "a fresh temp may be a live save");

    let later = SystemTime::now() + STALE_TEMP_AGE + Duration::from_secs(1);
    sweep_temps(&folder, later);
    assert!(!temp.exists());
}

#[test]
fn the_sweep_leaves_other_files_alone() {
    let root = TempRoot::new();
    let folder = root.path.join(CANVAS_DIRNAME);
    std::fs::create_dir_all(&folder).expect("make the managed folder");
    let canvas = folder.join("Board.tcanvas");
    let notes = folder.join("notes.txt");
    // A name that starts like a temp but is not one; a canvas renamed outside
    // the app must survive the sweep.
    let lookalike = folder.join(".tcanvas-tmp-board.tcanvas");
    std::fs::write(&canvas, b"{}").expect("write the canvas");
    std::fs::write(&notes, b"text").expect("write the notes");
    std::fs::write(&lookalike, b"{}").expect("write the lookalike");

    sweep_temps(&folder, SystemTime::now() + 10 * STALE_TEMP_AGE);
    assert!(canvas.is_file());
    assert!(notes.is_file());
    assert!(lookalike.is_file());
}

/// A file already at the copy target is never replaced, and the failed copy
/// leaves no temp file behind.
#[test]
fn a_copy_never_replaces_a_file_at_its_target() {
    let root = TempRoot::new();
    let from = root.path.join("from.tcanvas");
    let to = root.path.join("to.tcanvas");
    std::fs::write(&from, b"new").expect("write the source");
    std::fs::write(&to, b"kept").expect("write the target");

    let error = copy_atomic(&from, &to).expect_err("the target is taken");

    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&to).expect("read the target"), b"kept");
    let leftovers = std::fs::read_dir(&root.path)
        .expect("list the root")
        .flatten()
        .filter(|entry| is_temp_name(&entry.file_name().to_string_lossy()))
        .count();
    assert_eq!(leftovers, 0);
}

/// Creating a canvas over a file another program wrote keeps that file and
/// leaves no temp file behind.
#[test]
fn create_keeps_a_file_already_at_the_name() {
    let root = TempRoot::new();
    let store = root.store();
    let folder = root.path.join("canvases");
    std::fs::create_dir_all(&folder).expect("create the folder");
    let path = folder.join("Moodboard.tcanvas");
    std::fs::write(&path, b"kept").expect("write the file");

    let error = store.create("Moodboard").expect_err("the name is taken");

    assert!(matches!(error, StoreError::NameTaken(_)));
    assert_eq!(std::fs::read(&path).expect("read the file"), b"kept");
    let leftovers = std::fs::read_dir(&folder)
        .expect("list the root")
        .flatten()
        .filter(|entry| is_temp_name(&entry.file_name().to_string_lossy()))
        .count();
    assert_eq!(leftovers, 0);
}
