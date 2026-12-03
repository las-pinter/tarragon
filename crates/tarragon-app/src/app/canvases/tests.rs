use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::next_canvas_name;

/// The canvas files in `folder`.
fn canvas_files(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder)
        .expect("the folder reads")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tcanvas"))
        .count()
}

/// A temporary folder that removes itself on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "trg-canvas-names-{}-{}",
            tarragon_core::testing::run_tag(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create the temp dir");
        Self(dir)
    }

    fn take(&self, name: &str) {
        std::fs::write(self.0.join(name), b"{}").expect("write the canvas");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_relinked_item_takes_the_picked_file() {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};
    use tarragon_ui::canvas::SaveState;

    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    let picked = rig.dir.0.join("found.png");
    std::fs::write(&picked, b"x").expect("write the file");
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [100.0, 80.0]),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: "/refs/gone.png".to_owned(),
                    },
                },
            });
        });
    }
    rig.app.canvas_relink = Some((0, "/refs/gone.png".to_owned()));

    rig.app.relink_canvas_item(&rig.ctx, &picked);

    let items = &rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas stays open")
        .document
        .canvas()
        .items;
    let ItemKind::Image {
        source: ImageSource::Path { path },
    } = &items[0].kind
    else {
        panic!("the item is an image");
    };
    assert_eq!(path, &picked.to_string_lossy());
    assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);
    assert_eq!(rig.app.shell.canvas().notice(), None, "no stale notice");

    // The autosave writes the new path.
    let canvas = rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas stays open")
        .path
        .clone();
    rig.app.save_open_canvas(&rig.ctx);
    let saved = rig
        .app
        .canvas_store
        .load(&canvas)
        .expect("the canvas saved");
    let ItemKind::Image {
        source: ImageSource::Path { path },
    } = &saved.canvas().items[0].kind
    else {
        panic!("the item is an image");
    };
    assert_eq!(path, &picked.to_string_lossy());
}

#[test]
fn a_relink_to_a_file_that_cannot_be_shown_changes_nothing() {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    let notes = rig.dir.0.join("notes.txt");
    std::fs::write(&notes, b"text").expect("write the file");
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [100.0, 80.0]),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: "/refs/gone.png".to_owned(),
                    },
                },
            });
        });
    }
    rig.app.canvas_relink = Some((0, "/refs/gone.png".to_owned()));

    rig.app.relink_canvas_item(&rig.ctx, &notes);

    let items = &rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas stays open")
        .document
        .canvas()
        .items;
    let ItemKind::Image {
        source: ImageSource::Path { path },
    } = &items[0].kind
    else {
        panic!("the item is an image");
    };
    assert_eq!(path, "/refs/gone.png", "the item keeps its old path");
    assert_eq!(rig.app.canvas_relink, None, "the relink ends");
    assert_eq!(
        rig.app.shell.canvas().notice(),
        Some("That file cannot be shown"),
        "the failure shows in the Canvases workspace"
    );
}

#[test]
fn a_relink_answer_for_another_image_is_dropped() {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    let picked = rig.dir.0.join("found.png");
    std::fs::write(&picked, b"x").expect("write the file");
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [100.0, 80.0]),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: "/refs/gone.png".to_owned(),
                    },
                },
            });
        });
    }
    // The dialog was opened for another image in that slot.
    rig.app.canvas_relink = Some((0, "/refs/other.png".to_owned()));

    rig.app.relink_canvas_item(&rig.ctx, &picked);

    let items = &rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas stays open")
        .document
        .canvas()
        .items;
    let ItemKind::Image {
        source: ImageSource::Path { path },
    } = &items[0].kind
    else {
        panic!("the item is an image");
    };
    assert_eq!(path, "/refs/gone.png", "the stale answer changes nothing");
}

#[test]
fn a_relink_to_the_same_path_clears_the_missing_mark() {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    let picked = rig.dir.0.join("back.png");
    std::fs::write(&picked, b"x").expect("write the file");
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [100.0, 80.0]),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: picked.to_string_lossy().into_owned(),
                    },
                },
            });
        });
    }
    rig.app.canvas_missing.insert(picked.clone());
    rig.app.canvas_relink = Some((0, picked.to_string_lossy().into_owned()));

    rig.app.relink_canvas_item(&rig.ctx, &picked);

    assert!(
        !rig.app.canvas_missing.contains(&picked),
        "the file is back, so the missing mark goes"
    );
}

#[test]
fn a_change_is_written_once_the_autosave_debounce_passes() {
    use std::time::{Duration, Instant};

    use tarragon_canvas::{ImageSource, ItemKind};
    use tarragon_ui::canvas::SaveState;

    use crate::app::preview_tests::Rig;
    use crate::canvas::autosave::AUTOSAVE_DELAY;

    let mut rig = Rig::new(&[], &[], 1);
    let source = rig.dir.0.join("dropped.png");
    image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 160, 90, 255]))
        .save(&source)
        .expect("write the image");
    rig.app.create_canvas(&rig.ctx);
    let canvas = rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas opens")
        .path
        .clone();

    assert!(
        rig.app
            .drop_images(&rig.ctx, [0.0, 0.0], vec![source.clone()]),
        "the drop adds an image"
    );
    assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);
    assert!(
        rig.app.canvas_autosave.is_pending(),
        "an edit waits to save"
    );

    // Before the debounce passes, nothing is written.
    rig.app.save_canvas_due(&rig.ctx);
    assert_eq!(
        rig.app
            .canvas_store
            .load(&canvas)
            .expect("load")
            .canvas()
            .items
            .len(),
        0,
        "the pending save does not run early"
    );
    assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);

    // Mark the due time in the past, so the next pass runs the save now.
    let past = Instant::now()
        .checked_sub(AUTOSAVE_DELAY + Duration::from_millis(1))
        .expect("the clock is old enough");
    rig.app.canvas_autosave.mark(past);
    rig.app.save_canvas_due(&rig.ctx);

    assert!(!rig.app.canvas_autosave.is_pending(), "the save ran");
    assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Saved);
    let saved = rig.app.canvas_store.load(&canvas).expect("load");
    let ItemKind::Image {
        source: ImageSource::Path { path },
    } = &saved.canvas().items[0].kind
    else {
        panic!("the saved item is an image");
    };
    assert_eq!(path, &source.to_string_lossy());
}

#[test]
fn a_click_replaces_and_a_shift_click_toggles_the_canvas_selection() {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            for x in [0.0_f32, 200.0] {
                canvas.items.push(Item {
                    transform: Transform::new([x, 0.0], [100.0, 80.0]),
                    locked: false,
                    kind: ItemKind::Image {
                        source: ImageSource::Path {
                            path: "/refs/a.png".to_owned(),
                        },
                    },
                });
            }
        });
    }

    rig.app.select_item(0, false);
    assert_eq!(rig.app.canvas_selection, vec![0]);
    rig.app.select_item(1, true);
    assert_eq!(rig.app.canvas_selection, vec![0, 1]);
    rig.app.select_item(0, true);
    assert_eq!(rig.app.canvas_selection, vec![1]);
    rig.app.select_item(9, false);
    assert_eq!(
        rig.app.canvas_selection,
        vec![1],
        "an index past the end is ignored"
    );
}

#[test]
fn a_selection_rectangle_keeps_valid_sorted_unique_items() {
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            for x in [0.0_f32, 200.0] {
                canvas.items.push(Item {
                    transform: Transform::new([x, 0.0], [100.0, 80.0]),
                    locked: false,
                    kind: ItemKind::Image {
                        source: ImageSource::Path {
                            path: "/refs/a.png".to_owned(),
                        },
                    },
                });
            }
        });
    }

    rig.app.set_selection_rect(vec![1, 7, 1, 0]);
    assert_eq!(rig.app.canvas_selection, vec![0, 1]);
}

#[test]
fn opening_a_canvas_clears_the_selection() {
    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let path = rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas opens")
        .path
        .clone();
    rig.app.canvas_selection = vec![0];
    rig.app.open_canvas(&rig.ctx, &path);
    assert!(
        rig.app.canvas_selection.is_empty(),
        "a reopened canvas starts unselected"
    );
}

#[test]
fn a_transform_gesture_is_one_undo_step() {
    use crate::app::preview_tests::Rig;
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};
    use tarragon_ui::canvas::{ItemTransform, SaveState};

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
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
    }

    rig.app.apply_transform_items(vec![ItemTransform {
        item: 0,
        pos: [40.0, 30.0],
        size: [100.0, 80.0],
        rotation: 0.0,
    }]);
    let open = rig.app.canvas.as_ref().expect("the canvas opens");
    assert_eq!(open.document.canvas().items[0].transform.pos, [40.0, 30.0]);
    assert!(rig.app.canvas_autosave.is_pending(), "the change is saved");
    assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);

    // One undo step restores the seed position, not an intermediate drag.
    let open = rig.app.canvas.as_mut().expect("the canvas opens");
    assert!(open.document.undo());
    assert_eq!(open.document.canvas().items[0].transform.pos, [0.0, 0.0]);
}

#[test]
fn a_locked_item_ignores_a_transform() {
    use crate::app::preview_tests::Rig;
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};
    use tarragon_ui::canvas::ItemTransform;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                transform: Transform::new([0.0, 0.0], [100.0, 80.0]),
                locked: true,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: "/refs/a.png".to_owned(),
                    },
                },
            });
        });
    }

    rig.app.apply_transform_items(vec![ItemTransform {
        item: 0,
        pos: [40.0, 30.0],
        size: [100.0, 80.0],
        rotation: 0.0,
    }]);
    let open = rig.app.canvas.as_ref().expect("the canvas opens");
    assert_eq!(
        open.document.canvas().items[0].transform.pos,
        [0.0, 0.0],
        "a locked item keeps its place"
    );
    // One undo removes the seed edit and leaves an empty canvas, so the
    // ignored transform added no undo step.
    let open = rig.app.canvas.as_mut().expect("the canvas opens");
    assert!(open.document.undo());
    assert_eq!(open.document.canvas().items.len(), 0);
}

#[test]
fn a_pending_edit_is_written_before_a_canvas_switch() {
    use crate::app::preview_tests::Rig;
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let first = rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas opens")
        .path
        .clone();
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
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
    }
    rig.app.mark_canvas_edit();
    assert!(rig.app.canvas_autosave.is_pending(), "the edit waits");

    // A switch inside the debounce writes the edit before it replaces the
    // open document.
    rig.app.create_canvas(&rig.ctx);

    let saved = rig.app.canvas_store.load(&first).expect("load");
    assert_eq!(
        saved.canvas().items.len(),
        1,
        "the switch wrote the pending edit"
    );
}

#[cfg(unix)]
#[test]
fn a_failed_save_keeps_the_open_canvas_on_a_switch() {
    use std::os::unix::fs::PermissionsExt;

    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let first = rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas opens")
        .path
        .clone();
    let other = rig.app.canvas_store.create("Other").expect("create");
    rig.app.mark_canvas_edit();
    let folder = first.parent().expect("a folder").to_path_buf();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555))
        .expect("lock the folder");

    let opened = rig.app.open_canvas(&rig.ctx, &other);

    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755))
        .expect("unlock the folder");
    assert!(!opened, "a switch is refused while the save fails");
    assert_eq!(
        rig.app.canvas.as_ref().expect("the canvas stays open").path,
        first,
        "the open canvas and its unsaved edit stay"
    );
    assert!(rig.app.canvas_autosave.is_pending(), "the edit still waits");
    assert!(
        rig.app.shell.canvas().notice().is_some(),
        "the notice says why the switch was refused"
    );
}

#[test]
fn a_canvas_switch_publishes_the_new_canvas() {
    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    assert!(
        rig.app.publish_canvas_items(),
        "the first canvas publishes its rows"
    );
    assert!(
        !rig.app.publish_canvas_items(),
        "a frame without an edit publishes nothing"
    );

    let second = rig.app.canvas_store.create("Second").expect("create");
    assert!(rig.app.open_canvas(&rig.ctx, &second));
    assert!(
        rig.app.publish_canvas_items(),
        "a switch publishes even when the new canvas sits at the same revision"
    );
}

#[test]
fn the_gallery_publishes_no_canvas_rows() {
    use crate::app::preview_tests::Rig;
    use tarragon_ui::shell::Workspace;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.shell.set_workspace(Workspace::Gallery);
    rig.app.create_canvas(&rig.ctx);
    rig.app.sync_canvases(&rig.ctx);
    assert_eq!(
        rig.app.canvas_revision, None,
        "the Gallery frames rebuild no rows"
    );

    rig.app.shell.set_workspace(Workspace::Canvases);
    rig.app.sync_canvases(&rig.ctx);
    assert!(
        rig.app.canvas_revision.is_some(),
        "the board's first frame publishes its rows"
    );
}

#[test]
fn a_failed_open_clears_the_item_rows() {
    use crate::app::preview_tests::Rig;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    assert!(
        rig.app.publish_canvas_items(),
        "the canvas publishes its rows"
    );

    let missing = rig.app.canvas_store.root().join("Gone.tcanvas");
    assert!(!rig.app.open_canvas(&rig.ctx, &missing), "the open fails");
    assert!(
        !rig.app.publish_canvas_items(),
        "the failed open cleared the rows and settled the gate"
    );
}

#[test]
fn a_refused_save_creates_no_canvas() {
    use crate::app::preview_tests::Rig;
    use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let first = rig
        .app
        .canvas
        .as_ref()
        .expect("the canvas opens")
        .path
        .clone();
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(Item {
                // A non-finite transform makes the save fail.
                transform: Transform::new([f32::NAN, 0.0], [100.0, 80.0]),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: "/refs/a.png".to_owned(),
                    },
                },
            });
        });
    }
    rig.app.mark_canvas_edit();
    let folder = first.parent().expect("a folder").to_path_buf();
    let files = canvas_files(&folder);

    rig.app.create_canvas(&rig.ctx);

    assert_eq!(
        canvas_files(&folder),
        files,
        "a refused save creates no canvas file"
    );
    assert_eq!(
        rig.app.canvas.as_ref().expect("the canvas stays open").path,
        first
    );
}

#[test]
fn a_drawing_add_is_one_undo_step() {
    use crate::app::preview_tests::Rig;
    use tarragon_canvas::{Ink, ItemKind};
    use tarragon_ui::canvas::SaveState;

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    rig.app.apply_drawing(
        [10.0, 20.0],
        [40.0, 10.0],
        ItemKind::Stroke {
            ink: Ink {
                rgba: [224, 101, 64, 255],
            },
            width: 2.0,
            points: vec![[10.0, 25.0], [50.0, 25.0]],
        },
    );
    let len = |rig: &Rig| {
        rig.app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas()
            .items
            .len()
    };
    assert_eq!(len(&rig), 1, "the stroke is stored");
    assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Unsaved);
    rig.app.undo_canvas();
    assert_eq!(len(&rig), 0, "one step removes the stroke");
}

#[test]
fn a_drawing_add_refuses_another_kind() {
    use crate::app::preview_tests::Rig;
    use tarragon_canvas::{ImageSource, ItemKind};

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    rig.app.apply_drawing(
        [0.0, 0.0],
        [10.0, 10.0],
        ItemKind::Image {
            source: ImageSource::Path {
                path: "/refs/a.png".to_owned(),
            },
        },
    );
    assert_eq!(
        rig.app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas()
            .items
            .len(),
        0,
        "only a drawing kind is stored"
    );
    assert!(
        !rig.app.canvas_autosave.is_pending(),
        "a refused add saves nothing"
    );
}

#[test]
fn the_eraser_removes_only_a_drawing() {
    use crate::app::preview_tests::Rig;
    use tarragon_canvas::{ImageSource, Ink, Item, ItemKind, Transform};

    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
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
            canvas.items.push(Item {
                transform: Transform::new([10.0, 10.0], [40.0, 10.0]),
                locked: false,
                kind: ItemKind::Rect {
                    ink: Ink {
                        rgba: [255, 255, 255, 255],
                    },
                    width: 2.0,
                },
            });
        });
    }
    let len = |rig: &Rig| {
        rig.app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .document
            .canvas()
            .items
            .len()
    };

    rig.app.erase_drawing(0);
    assert_eq!(len(&rig), 2, "an image is never erased");
    rig.app.erase_drawing(9);
    assert_eq!(len(&rig), 2, "a stale index erases nothing");

    rig.app.erase_drawing(1);
    assert_eq!(len(&rig), 1, "the drawing is removed");
    rig.app.undo_canvas();
    assert_eq!(len(&rig), 2, "one step restores it");
}

#[test]
fn the_first_free_canvas_name_skips_taken_files() {
    let dir = TempDir::new();
    assert_eq!(next_canvas_name(&dir.0), "Canvas");

    dir.take("Canvas.tcanvas");
    assert_eq!(next_canvas_name(&dir.0), "Canvas 2");

    dir.take("Canvas 2.tcanvas");
    assert_eq!(next_canvas_name(&dir.0), "Canvas 3");
}
