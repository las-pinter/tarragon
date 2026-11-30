//! The Canvases workspace wiring: the list, the open document, and the
//! save state. The textures live in `canvases::textures`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::Context;
use eframe::egui::TextureHandle;
use tarragon_canvas::{Document, ImageSource, ItemKind};
use tarragon_core::format::is_supported;
use tarragon_core::tier::Tier;
use tarragon_ui::canvas::{CanvasEvent, CanvasRow, ItemTransform, SaveState};
use tarragon_ui::shell::Workspace;

use super::App;
use super::prefs::ask_dialog;
use crate::canvas::autosave::{AUTOSAVE_DELAY, Autosave};
use crate::canvas::files::file_name;
use crate::picker::Purpose;
use crate::sidebar;

mod actions;
mod strip;
mod textures;

pub(super) use self::strip::{StripState, read_override};

/// The open canvas and the file it came from.
pub(super) struct OpenCanvas {
    pub(super) path: PathBuf,
    pub(super) document: Document,
}

/// One uploaded canvas image texture and the tier it holds.
pub(super) struct CanvasTexture {
    pub(super) handle: TextureHandle,
    pub(super) tier: Tier,
}

impl App {
    /// Keep the canvas list, the open document, the strip, and the textures
    /// in step with the shell.
    pub(super) fn sync_canvases(&mut self, ctx: &Context) {
        let workspace = self.shell.workspace();
        if workspace != self.seen_workspace {
            self.seen_workspace = workspace;
            self.canvas_rows_ready = false;
            if workspace == Workspace::Gallery {
                // The tile menu's "Add to canvas" submenu needs the names
                // before the Canvases view is opened.
                self.refresh_canvas_rows();
            }
        }
        if self.apply_canvas_events(ctx) {
            // The shell painted before these choices ran.
            ctx.request_repaint();
        }
        if workspace == Workspace::Canvases && !self.canvas_rows_ready {
            self.canvas_rows_ready = true;
            self.refresh_canvas_rows();
            ctx.request_repaint();
        }
        self.sync_canvas_generation();
        if workspace == Workspace::Canvases {
            // The Gallery workspace draws no strip, so it pays no cost for it.
            self.sync_canvas_strip(ctx);
        }
        self.take_canvas_results(ctx);
        self.request_canvas_textures(ctx);
        self.publish_canvas_images();
        self.take_file_drops(ctx);
        self.save_canvas_due(ctx);
        if self.canvas_autosave.is_pending() {
            // No input follows an edit, so the due save needs a frame.
            ctx.request_repaint_after(AUTOSAVE_DELAY);
        }
    }

    /// Take the choices the Canvases view reported; true when there were any.
    fn apply_canvas_events(&mut self, ctx: &Context) -> bool {
        let events = self.shell.take_canvas_events();
        let had = !events.is_empty();
        for event in events {
            match event {
                CanvasEvent::New => self.create_canvas(),
                CanvasEvent::Open(path) => self.open_canvas(&path),
                CanvasEvent::PickStripFolder => {
                    let start = self.canvas_strip.shown.clone();
                    ask_dialog(ctx, Purpose::CanvasStrip, start);
                }
                CanvasEvent::FollowGallery => self.set_strip_folder(None),
                CanvasEvent::Relink(item) => self.pick_relink(ctx, item),
                CanvasEvent::DropImages { paths, at } => {
                    self.drop_images(at, paths);
                    ctx.request_repaint();
                }
                CanvasEvent::Select { item, additive } => self.select_item(item, additive),
                CanvasEvent::ClearSelection => self.canvas_selection.clear(),
                CanvasEvent::SelectRect(items) => self.set_selection_rect(items),
                CanvasEvent::TransformItems(items) => self.apply_transform_items(items),
                CanvasEvent::Crop { item, crop } => self.apply_crop(item, crop),
                CanvasEvent::Action(action) => self.apply_selection_action(action),
                CanvasEvent::Undo => self.undo_canvas(),
                CanvasEvent::Redo => self.redo_canvas(),
            }
        }
        if had {
            self.shell
                .canvas_mut()
                .set_selection(&self.canvas_selection);
        }
        had
    }

    /// Apply one selection click: replace the selection, or with `additive`
    /// toggle the item. An index outside the open canvas is ignored.
    fn select_item(&mut self, item: usize, additive: bool) {
        let len = self
            .canvas
            .as_ref()
            .map_or(0, |open| open.document.canvas().items.len());
        if item >= len {
            return;
        }
        if !additive {
            self.canvas_selection.clear();
            self.canvas_selection.push(item);
            return;
        }
        if let Some(index) = self
            .canvas_selection
            .iter()
            .position(|&selected| selected == item)
        {
            self.canvas_selection.remove(index);
        } else {
            self.canvas_selection.push(item);
            self.canvas_selection.sort_unstable();
        }
    }

    /// Replace the selection with the rectangle's items, keeping only valid,
    /// unique indices in order.
    fn set_selection_rect(&mut self, items: Vec<usize>) {
        let len = self
            .canvas
            .as_ref()
            .map_or(0, |open| open.document.canvas().items.len());
        self.canvas_selection = items.into_iter().filter(|&item| item < len).collect();
        self.canvas_selection.sort_unstable();
        self.canvas_selection.dedup();
    }

    /// Apply the transforms a finished gesture reports. Locked items and
    /// no-op changes are skipped, and the whole gesture is one undo step.
    fn apply_transform_items(&mut self, items: Vec<ItemTransform>) {
        let Some(open) = &self.canvas else {
            return;
        };
        let len = open.document.canvas().items.len();
        let changes: Vec<ItemTransform> = items
            .into_iter()
            .filter(|transform| transform.item < len)
            .filter(|transform| {
                let item = &open.document.canvas().items[transform.item];
                !item.locked
                    && (differs(item.transform.pos[0], transform.pos[0])
                        || differs(item.transform.pos[1], transform.pos[1])
                        || differs(item.transform.size[0], transform.size[0])
                        || differs(item.transform.size[1], transform.size[1])
                        || differs(item.transform.rotation, transform.rotation))
            })
            .collect();
        if changes.is_empty() {
            return;
        }
        let Some(open) = &mut self.canvas else {
            return;
        };
        open.document.edit(|canvas| {
            for change in &changes {
                if let Some(item) = canvas.items.get_mut(change.item) {
                    item.transform.pos = change.pos;
                    item.transform.size = change.size;
                    item.transform.rotation = change.rotation;
                }
            }
        });
        self.mark_canvas_edit();
    }

    /// Mark the open canvas changed and due for the next autosave.
    pub(super) fn mark_canvas_edit(&mut self) {
        self.canvas_autosave.mark(Instant::now());
        self.shell.canvas_mut().set_save_state(SaveState::Unsaved);
    }

    /// Put files dropped from a file manager on the board at the pointer.
    ///
    /// Wayland delivers no file drops, so the strip and the Gallery submenu
    /// are its intake.
    fn take_file_drops(&mut self, ctx: &Context) {
        if self.shell.workspace() != Workspace::Canvases {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let Some(position) = ctx.input(|input| input.pointer.latest_pos()) else {
            return;
        };
        if let Some(at) = self.shell.canvas().point_to_scene(position) {
            self.drop_images(at, dropped);
            ctx.request_repaint();
        }
    }

    /// Ask for the file the missing item at `item` should point to. The
    /// item's path is kept with the index, so an answer lands only while the
    /// slot still holds that image.
    fn pick_relink(&mut self, ctx: &Context, item: usize) {
        let target = self.canvas.as_ref().and_then(|open| {
            let canvas = open.document.canvas();
            match canvas.items.get(item).map(|item| &item.kind) {
                Some(ItemKind::Image {
                    source: ImageSource::Path { path },
                }) => Some(path.clone()),
                _ => None,
            }
        });
        let Some(expected) = target else {
            return;
        };
        let start = PathBuf::from(&expected).parent().map(Path::to_path_buf);
        // A dialog that is already open keeps its own item; only a started
        // dialog may claim this one.
        if ask_dialog(ctx, Purpose::CanvasRelink, start) {
            self.canvas_relink = Some((item, expected));
        }
    }

    /// Point the missing item the dialog was opened for at the picked file.
    /// The change saves with the next autosave.
    pub(super) fn relink_canvas_item(&mut self, ctx: &Context, picked: &Path) {
        let Some((item, expected)) = self.canvas_relink.take() else {
            return;
        };
        if self.canvas.is_none() {
            return;
        }
        let picked = sidebar::normalize(picked);
        if !picked.is_file() || picked.to_str().is_none() || !is_supported(&picked) {
            // The user is in the Canvases workspace, so the Gallery notice
            // would not be seen.
            self.shell
                .canvas_mut()
                .set_notice(Some("That file cannot be shown".to_owned()));
            ctx.request_repaint();
            return;
        }
        let Some(open) = &mut self.canvas else {
            return;
        };
        // The item must still be an image at that index, and the path must
        // really change, so a stale answer records no undo step.
        let current = match open
            .document
            .canvas()
            .items
            .get(item)
            .map(|item| &item.kind)
        {
            Some(ItemKind::Image {
                source: ImageSource::Path { path },
            }) => path.clone(),
            _ => return,
        };
        if current != expected {
            // The document moved under the open dialog; the answer belongs to
            // an image that is no longer at that slot.
            return;
        }
        let new = picked.to_string_lossy().into_owned();
        if current == new {
            // The file is back at its own path: clear the stale marks.
            self.canvas_missing.remove(&picked);
            self.canvas_failed.remove(&picked);
            self.shell.canvas_mut().set_notice(None);
            ctx.request_repaint();
            return;
        }
        open.document.edit(|canvas| {
            if let Some(ItemKind::Image {
                source: ImageSource::Path { path },
            }) = canvas.items.get_mut(item).map(|item| &mut item.kind)
            {
                path.clone_from(&new);
            }
        });
        self.canvas_missing.remove(Path::new(&current));
        self.canvas_missing.remove(&picked);
        self.canvas_failed.remove(&picked);
        self.mark_canvas_edit();
        self.shell.canvas_mut().set_notice(None);
    }

    /// Create an empty canvas under a free name and open it.
    fn create_canvas(&mut self) {
        let name = next_canvas_name(self.canvas_store.root());
        match self.canvas_store.create(&name) {
            Ok(path) => {
                self.refresh_canvas_rows();
                self.open_canvas(&path);
            }
            Err(error) => tracing::warn!("cannot create a canvas: {error}"),
        }
    }

    /// Load the canvas at `path` and keep its document open.
    ///
    /// A canvas that cannot be read leaves no selection and no save mark, so
    /// the mark never describes a canvas that is not open.
    fn open_canvas(&mut self, path: &Path) {
        match self.canvas_store.load(path) {
            Ok(document) => {
                self.reset_canvas_textures();
                self.canvas = Some(OpenCanvas {
                    path: path.to_path_buf(),
                    document,
                });
                self.canvas_autosave = Autosave::new();
                self.canvas_failed.clear();
                self.canvas_relink = None;
                self.canvas_selection.clear();
                self.shell.canvas_mut().set_notice(None);
                self.refresh_canvas_missing();
                let canvas = self.shell.canvas_mut();
                canvas.select(Some(path.to_path_buf()));
                canvas.set_save_state(SaveState::Saved);
                canvas.set_selection(&[]);
                canvas.reset_gesture();
                self.refresh_canvas_rows();
            }
            Err(error) => {
                tracing::warn!("cannot open the canvas {}: {error}", path.display());
                self.reset_canvas_textures();
                self.canvas = None;
                self.canvas_missing.clear();
                self.canvas_failed.clear();
                self.canvas_selection.clear();
                let canvas = self.shell.canvas_mut();
                canvas.select(None);
                canvas.set_save_state(SaveState::None);
                canvas.set_selection(&[]);
                canvas.reset_gesture();
            }
        }
    }

    /// Read the store's list into the view and the tile menu. A failed read
    /// keeps the shown list.
    pub(super) fn refresh_canvas_rows(&mut self) {
        let entries = match self.canvas_store.list() {
            Ok(entries) => entries,
            Err(error) => {
                tracing::warn!("cannot list the canvases: {error}");
                return;
            }
        };
        let rows = entries
            .iter()
            .map(|entry| CanvasRow::new(entry.path.clone(), entry.name.clone(), entry.missing))
            .collect();
        let choices = entries
            .into_iter()
            .filter(|entry| !entry.missing)
            .map(|entry| (entry.path, entry.name))
            .collect();
        self.shell.gallery_mut().set_canvas_choices(choices);
        self.shell.canvas_mut().set_rows(rows);
    }

    /// Mark every image item whose file is gone. It runs on open and after a
    /// save, never per frame.
    fn refresh_canvas_missing(&mut self) {
        let missing: HashSet<PathBuf> = self
            .canvas
            .as_ref()
            .map(|open| {
                open.document
                    .canvas()
                    .items
                    .iter()
                    .filter_map(|item| match &item.kind {
                        ItemKind::Image {
                            source: ImageSource::Path { path },
                        } => {
                            let path = PathBuf::from(path);
                            (!path.is_file()).then_some(path)
                        }
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.canvas_missing = missing;
    }

    /// A folder open drops the canvas jobs that were in flight, so the canvas
    /// asks for them again.
    fn sync_canvas_generation(&mut self) {
        let generation = self.thumbs.generation();
        if generation != self.canvas_generation {
            self.canvas_generation = generation;
            self.canvas_inflight.clear();
        }
    }

    /// Save the open canvas once the debounce has passed.
    fn save_canvas_due(&mut self, ctx: &Context) {
        if !self.canvas_autosave.take_due(Instant::now()) {
            return;
        }
        self.save_open_canvas(ctx);
    }

    /// Write the open canvas now and set the save mark to match.
    fn save_open_canvas(&mut self, ctx: &Context) {
        let Some(open) = &self.canvas else {
            return;
        };
        match self.canvas_store.save(&open.document, &open.path) {
            Ok(()) => {
                // The file now matches the document, so a debounced save that
                // was already armed would only write the same bytes again.
                self.canvas_autosave = Autosave::new();
                self.shell.canvas_mut().set_save_state(SaveState::Saved);
                self.refresh_canvas_missing();
            }
            Err(error) => {
                tracing::warn!("cannot save the canvas {}: {error}", open.path.display());
                self.mark_canvas_edit();
            }
        }
        ctx.request_repaint();
    }

    /// Add the Gallery's selection to a canvas: open it, append the images
    /// under its content, save at once, and switch to the canvas.
    pub(super) fn add_to_canvas(&mut self, ctx: &Context, canvas: &Path, paths: Vec<PathBuf>) {
        self.open_canvas(canvas);
        if self.canvas.is_none() {
            self.notify(ctx, "Cannot open the canvas".to_owned());
            return;
        }
        if !self.append_images(paths) {
            self.notify(ctx, "No image could be added".to_owned());
            return;
        }
        self.save_open_canvas(ctx);
        self.shell.set_workspace(Workspace::Canvases);
        ctx.request_repaint();
    }
}

/// The first free "Canvas", "Canvas 2", ... name in `root`.
fn next_canvas_name(root: &Path) -> String {
    let mut number = 1;
    loop {
        let name = if number == 1 {
            "Canvas".to_owned()
        } else {
            format!("Canvas {number}")
        };
        if !root.join(file_name(&name)).exists() {
            return name;
        }
        number += 1;
    }
}

/// Whether two transform components differ past a tiny tolerance, so a
/// zero-movement gesture adds no undo step.
fn differs(a: f32, b: f32) -> bool {
    (a - b).abs() > 1e-3
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::next_canvas_name;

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
        rig.app.create_canvas();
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
        rig.app.create_canvas();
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
        rig.app.create_canvas();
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
        rig.app.create_canvas();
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
        rig.app.create_canvas();
        let canvas = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .path
            .clone();

        assert!(
            rig.app.drop_images([0.0, 0.0], vec![source.clone()]),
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
        rig.app.create_canvas();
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
        rig.app.create_canvas();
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
        rig.app.create_canvas();
        let path = rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas opens")
            .path
            .clone();
        rig.app.canvas_selection = vec![0];
        rig.app.open_canvas(&path);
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
        rig.app.create_canvas();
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
        rig.app.create_canvas();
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
    fn the_first_free_canvas_name_skips_taken_files() {
        let dir = TempDir::new();
        assert_eq!(next_canvas_name(&dir.0), "Canvas");

        dir.take("Canvas.tcanvas");
        assert_eq!(next_canvas_name(&dir.0), "Canvas 2");

        dir.take("Canvas 2.tcanvas");
        assert_eq!(next_canvas_name(&dir.0), "Canvas 3");
    }
}
