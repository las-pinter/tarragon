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
mod drawings;
pub(super) mod export;
#[cfg(test)]
mod kinds_tests;
mod links;
mod manage;
mod strip;
mod texts;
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
        self.take_canvas_link_results(ctx);
        self.poll_canvas_export(ctx);
        if workspace == Workspace::Canvases {
            self.request_canvas_links(ctx);
        }
        self.request_canvas_textures(ctx);
        // The Gallery draws no board, and the view's rows persist across the
        // switch, so only the Canvases workspace rebuilds them.
        if workspace == Workspace::Canvases {
            self.publish_canvas_images();
            self.publish_canvas_items();
        }
        self.take_file_drops(ctx);
        self.save_canvas_due(ctx);
        if self.canvas_autosave.is_pending() {
            // No input follows an edit, so the due save needs a frame.
            ctx.request_repaint_after(AUTOSAVE_DELAY);
        }
    }

    /// Rebuild the text and drawing rows only when the document changed;
    /// true when they were rebuilt.
    ///
    /// Both row lists are derived from the document's items, so a frame
    /// without an edit has nothing new to publish. With no canvas open the
    /// rows are cleared once, when the open revision leaves.
    fn publish_canvas_items(&mut self) -> bool {
        let revision = self.canvas.as_ref().map(|open| open.document.revision());
        if self.canvas_revision == revision {
            return false;
        }
        self.canvas_revision = revision;
        self.publish_item_rows();
        true
    }

    /// Hand the view the open canvas's text and drawing rows; with no canvas
    /// open the same pair clears them.
    fn publish_item_rows(&mut self) {
        self.publish_canvas_texts();
        self.publish_canvas_drawings();
    }

    /// Take the choices the Canvases view reported; true when there were any.
    fn apply_canvas_events(&mut self, ctx: &Context) -> bool {
        let events = self.shell.take_canvas_events();
        let had = !events.is_empty();
        // A canvas switch runs after the frame's other events, so an edit made
        // in that frame lands on the canvas it was made on.
        let (switches, others): (Vec<_>, Vec<_>) = events
            .into_iter()
            .partition(|event| matches!(event, CanvasEvent::New | CanvasEvent::Open(_)));
        for event in others.into_iter().chain(switches) {
            match event {
                CanvasEvent::New => self.create_canvas(ctx),
                CanvasEvent::Open(path) => {
                    self.open_canvas(ctx, &path);
                }
                CanvasEvent::Rename { path, name } => self.rename_canvas(ctx, &path, &name),
                CanvasEvent::Duplicate(path) => self.duplicate_canvas(ctx, &path),
                CanvasEvent::Delete(path) => self.delete_canvas(&path),
                CanvasEvent::PickStripFolder => {
                    let start = self.canvas_strip.shown.clone();
                    ask_dialog(ctx, Purpose::CanvasStrip, start);
                }
                CanvasEvent::FollowGallery => self.set_strip_folder(None),
                CanvasEvent::Relink(item) => self.pick_relink(ctx, item),
                CanvasEvent::Retry(item) => self.retry_canvas_link(item),
                CanvasEvent::PasteLink { at } => self.paste_link(ctx, at),
                CanvasEvent::AskLink { at } => self.ask_link(ctx, at),
                CanvasEvent::AddLink { url, at } => self.add_link(ctx, &url, at),
                CanvasEvent::DropImages { paths, at } => {
                    self.drop_images(ctx, at, paths);
                    ctx.request_repaint();
                }
                CanvasEvent::Select { item, additive } => self.select_item(item, additive),
                CanvasEvent::ClearSelection => self.canvas_selection.clear(),
                CanvasEvent::SelectRect(items) => self.set_selection_rect(items),
                CanvasEvent::TransformItems(items) => self.apply_transform_items(items),
                CanvasEvent::Crop { item, crop } => self.apply_crop(item, crop),
                CanvasEvent::SetText {
                    item,
                    at,
                    size,
                    kind,
                    ink,
                    text,
                } => self.apply_text(item, at, size, kind, ink, text),
                CanvasEvent::SetTextSize { size, frames } => self.apply_text_size(size, &frames),
                CanvasEvent::AddDrawing { kind, at, size } => self.apply_drawing(at, size, kind),
                CanvasEvent::Erase { item } => self.erase_drawing(item),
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
                let origin = item.origin();
                !item.locked
                    && (differs(origin[0], transform.pos[0])
                        || differs(origin[1], transform.pos[1])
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
                    // A stroke, an arrow, or a line keeps its geometry in its
                    // points, so they move with the transform.
                    let origin = item.origin();
                    item.translate([change.pos[0] - origin[0], change.pos[1] - origin[1]]);
                    item.transform.size = change.size;
                    item.transform.rotation = change.rotation;
                }
            }
        });
        self.mark_canvas_edit();
        // A download that landed mid-gesture was overwritten by the stored
        // start size; the placeholder takes its aspect again.
        self.refit_ready_links();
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
            self.drop_images(ctx, at, dropped);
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
    pub(crate) fn create_canvas(&mut self, ctx: &Context) {
        if !self.flush_canvas_save(ctx) {
            return;
        }
        let name = next_canvas_name(self.canvas_store.root());
        match self.canvas_store.create(&name) {
            Ok(path) => {
                self.refresh_canvas_rows();
                self.open_canvas(ctx, &path);
            }
            Err(error) => tracing::warn!("cannot create a canvas: {error}"),
        }
    }

    /// Load the canvas at `path` and keep its document open; true when the
    /// target is open.
    ///
    /// A canvas that cannot be read leaves no selection and no save mark, so
    /// the mark never describes a canvas that is not open. A pending debounced
    /// edit of the open canvas is written first; when that write fails, the
    /// open canvas stays so the edit is not lost.
    fn open_canvas(&mut self, ctx: &Context, path: &Path) -> bool {
        if !self.flush_canvas_save(ctx) {
            return false;
        }
        match self.canvas_store.load(path) {
            Ok(document) => {
                self.reset_canvas_textures();
                self.canvas = Some(OpenCanvas {
                    path: path.to_path_buf(),
                    document,
                });
                self.canvas_autosave = Autosave::new();
                self.canvas_revision = None;
                self.canvas_failed.clear();
                self.canvas_relink = None;
                self.canvas_links.forget_states();
                self.canvas_selection.clear();
                self.shell.canvas_mut().set_notice(None);
                self.refresh_canvas_missing();
                let canvas = self.shell.canvas_mut();
                canvas.select(Some(path.to_path_buf()));
                canvas.set_save_state(SaveState::Saved);
                canvas.set_selection(&[]);
                canvas.reset_gesture();
                self.refresh_canvas_rows();
                self.refit_ready_links();
                true
            }
            Err(error) => {
                tracing::warn!("cannot open the canvas {}: {error}", path.display());
                self.close_canvas();
                false
            }
        }
    }

    /// Leave no canvas open. A pending debounced edit is dropped, so the
    /// caller writes it first when it must survive.
    pub(super) fn close_canvas(&mut self) {
        self.reset_canvas_textures();
        self.canvas = None;
        self.canvas_autosave = Autosave::new();
        // The gate cannot clear the rows itself: with no canvas open and no
        // cached revision the two compare equal, so clear here.
        self.canvas_revision = None;
        self.publish_item_rows();
        self.canvas_missing.clear();
        self.canvas_failed.clear();
        self.canvas_selection.clear();
        let canvas = self.shell.canvas_mut();
        canvas.select(None);
        canvas.set_save_state(SaveState::None);
        canvas.set_selection(&[]);
        canvas.reset_gesture();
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

    /// Write a pending debounced edit before the open document is replaced;
    /// true when nothing waits or the write succeeded. A failed write shows
    /// the reason and keeps the open canvas.
    fn flush_canvas_save(&mut self, ctx: &Context) -> bool {
        if !self.canvas_autosave.is_pending() || self.save_open_canvas(ctx) {
            return true;
        }
        self.shell
            .canvas_mut()
            .set_notice(Some("Cannot save the open canvas".to_owned()));
        false
    }

    /// Save the open canvas once the debounce has passed.
    fn save_canvas_due(&mut self, ctx: &Context) {
        if !self.canvas_autosave.take_due(Instant::now()) {
            return;
        }
        self.save_open_canvas(ctx);
    }

    /// Write the open canvas now and set the save mark to match; true when
    /// the file matches the open document.
    fn save_open_canvas(&mut self, ctx: &Context) -> bool {
        let Some(open) = &self.canvas else {
            return true;
        };
        let saved = match self.canvas_store.save(&open.document, &open.path) {
            Ok(()) => {
                // The file now matches the document, so a debounced save that
                // was already armed would only write the same bytes again.
                self.canvas_autosave = Autosave::new();
                self.shell.canvas_mut().set_save_state(SaveState::Saved);
                self.refresh_canvas_missing();
                true
            }
            Err(error) => {
                tracing::warn!("cannot save the canvas {}: {error}", open.path.display());
                self.mark_canvas_edit();
                false
            }
        };
        ctx.request_repaint();
        saved
    }

    /// Add the Gallery's selection to a canvas: open it, append the images
    /// under its content, save at once, and switch to the canvas.
    pub(super) fn add_to_canvas(&mut self, ctx: &Context, canvas: &Path, paths: Vec<PathBuf>) {
        // An editor left open in the Canvases workspace commits to the canvas
        // it was typed on before another one replaces it.
        self.shell.canvas_mut().commit_open_editor(ctx);
        self.apply_canvas_events(ctx);
        if !self.open_canvas(ctx, canvas) {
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
mod tests;
