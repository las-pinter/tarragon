//! The Canvases workspace wiring: the list, the open document, and the
//! save state. The textures live in `canvases::textures`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::Context;
use eframe::egui::TextureHandle;
use tarragon_canvas::{Document, ImageSource, ItemKind};
use tarragon_core::tier::Tier;
use tarragon_ui::canvas::{CanvasEvent, CanvasRow, SaveState};
use tarragon_ui::shell::Workspace;

use super::App;
use super::prefs::ask_folder;
use crate::canvas::autosave::{AUTOSAVE_DELAY, Autosave};
use crate::canvas::files::file_name;
use crate::picker::Purpose;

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
                    ask_folder(ctx, Purpose::CanvasStrip, start);
                }
                CanvasEvent::FollowGallery => self.set_strip_folder(None),
                CanvasEvent::DropImages { paths, at } => {
                    self.drop_images(at, paths);
                    ctx.request_repaint();
                }
            }
        }
        had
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
                self.refresh_canvas_missing();
                let canvas = self.shell.canvas_mut();
                canvas.select(Some(path.to_path_buf()));
                canvas.set_save_state(SaveState::Saved);
                self.refresh_canvas_rows();
            }
            Err(error) => {
                tracing::warn!("cannot open the canvas {}: {error}", path.display());
                self.reset_canvas_textures();
                self.canvas = None;
                self.canvas_missing.clear();
                self.canvas_failed.clear();
                let canvas = self.shell.canvas_mut();
                canvas.select(None);
                canvas.set_save_state(SaveState::None);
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
                self.shell.canvas_mut().set_save_state(SaveState::Saved);
                self.refresh_canvas_missing();
            }
            Err(error) => {
                tracing::warn!("cannot save the canvas {}: {error}", open.path.display());
                self.shell.canvas_mut().set_save_state(SaveState::Unsaved);
                self.canvas_autosave.mark(Instant::now());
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
    fn the_first_free_canvas_name_skips_taken_files() {
        let dir = TempDir::new();
        assert_eq!(next_canvas_name(&dir.0), "Canvas");

        dir.take("Canvas.tcanvas");
        assert_eq!(next_canvas_name(&dir.0), "Canvas 2");

        dir.take("Canvas 2.tcanvas");
        assert_eq!(next_canvas_name(&dir.0), "Canvas 3");
    }
}
