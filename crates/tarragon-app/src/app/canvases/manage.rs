//! Canvas management from the canvas list: rename, duplicate, and delete,
//! on the canvas store.

use std::path::Path;

use eframe::egui::Context;

use super::super::App;

impl App {
    /// Whether `path` is the open canvas.
    fn is_open_canvas(&self, path: &Path) -> bool {
        self.canvas.as_ref().is_some_and(|open| open.path == path)
    }

    /// Show `text` under the canvas list.
    fn canvas_notice(&mut self, text: &str) {
        self.shell.canvas_mut().set_notice(Some(text.to_owned()));
    }

    /// Give the canvas at `path` the name `name`. The open canvas is written
    /// first and stays open under its new path.
    pub(super) fn rename_canvas(&mut self, ctx: &Context, path: &Path, name: &str) {
        let open = self.is_open_canvas(path);
        if open && !self.flush_canvas_save(ctx) {
            return;
        }
        match self.canvas_store.rename(path, name) {
            Ok(target) => {
                if open && let Some(canvas) = &mut self.canvas {
                    canvas.path.clone_from(&target);
                    self.shell.canvas_mut().select(Some(target));
                }
                self.shell.canvas_mut().set_notice(None);
                self.refresh_canvas_rows();
            }
            Err(error) => {
                tracing::warn!("cannot rename the canvas {}: {error}", path.display());
                self.canvas_notice("Cannot rename the canvas");
            }
        }
        ctx.request_repaint();
    }

    /// Copy the canvas at `path` beside it. The open canvas is written first,
    /// so the copy holds its latest edits; it stays open.
    pub(super) fn duplicate_canvas(&mut self, ctx: &Context, path: &Path) {
        if self.is_open_canvas(path) && !self.flush_canvas_save(ctx) {
            return;
        }
        match self.canvas_store.duplicate(path) {
            Ok(_) => {
                self.shell.canvas_mut().set_notice(None);
                self.refresh_canvas_rows();
            }
            Err(error) => {
                tracing::warn!("cannot duplicate the canvas {}: {error}", path.display());
                self.canvas_notice("Cannot duplicate the canvas");
            }
        }
        ctx.request_repaint();
    }

    /// Move the canvas at `path` to the Trash. When it is the open canvas, it
    /// closes, and its unsaved edits go with it.
    pub(super) fn delete_canvas(&mut self, path: &Path) {
        match self.canvas_store.delete(path) {
            Ok(()) => {
                if self.is_open_canvas(path) {
                    self.close_canvas();
                }
                self.shell.canvas_mut().set_notice(None);
                self.refresh_canvas_rows();
            }
            Err(error) => {
                tracing::warn!("cannot delete the canvas {}: {error}", path.display());
                self.canvas_notice("Cannot move the canvas to the Trash");
            }
        }
    }
}

#[cfg(test)]
mod tests;
