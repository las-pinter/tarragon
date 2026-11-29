//! The Canvases workspace wiring: the list, New, and Open.

use std::path::Path;

use eframe::egui::Context;
use tarragon_ui::canvas::{CanvasEvent, CanvasRow, SaveState};
use tarragon_ui::shell::Workspace;

use super::App;
use crate::canvas::files::file_name;

impl App {
    /// Keep the canvas list and the open canvas in step with the shell.
    pub(super) fn sync_canvases(&mut self, ctx: &Context) {
        let workspace = self.shell.workspace();
        if workspace != self.seen_workspace {
            self.seen_workspace = workspace;
            self.canvas_rows_ready = false;
        }
        if self.apply_canvas_events() {
            // The shell painted before these choices ran.
            ctx.request_repaint();
        }
        if workspace == Workspace::Canvases && !self.canvas_rows_ready {
            self.canvas_rows_ready = true;
            self.refresh_canvas_rows();
            ctx.request_repaint();
        }
    }

    /// Take the choices the Canvases view reported; true when there were any.
    fn apply_canvas_events(&mut self) -> bool {
        let events = self.shell.take_canvas_events();
        let had = !events.is_empty();
        for event in events {
            match event {
                CanvasEvent::New => self.create_canvas(),
                CanvasEvent::Open(path) => self.open_canvas(&path),
            }
        }
        had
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

    /// Load the canvas at `path` and mark the save state.
    ///
    /// A canvas that cannot be read leaves no selection and no save mark, so
    /// the mark never describes a canvas that is not open.
    fn open_canvas(&mut self, path: &Path) {
        match self.canvas_store.load(path) {
            Ok(_document) => {
                let canvas = self.shell.canvas_mut();
                canvas.select(Some(path.to_path_buf()));
                canvas.set_save_state(SaveState::Saved);
                self.refresh_canvas_rows();
            }
            Err(error) => {
                tracing::warn!("cannot open the canvas {}: {error}", path.display());
                let canvas = self.shell.canvas_mut();
                canvas.select(None);
                canvas.set_save_state(SaveState::None);
            }
        }
    }

    /// Read the store's list into the view. A failed read keeps the shown list.
    fn refresh_canvas_rows(&mut self) {
        let rows = match self.canvas_store.list() {
            Ok(entries) => entries
                .into_iter()
                .map(|entry| CanvasRow::new(entry.path, entry.name, entry.missing))
                .collect(),
            Err(error) => {
                tracing::warn!("cannot list the canvases: {error}");
                return;
            }
        };
        self.shell.canvas_mut().set_rows(rows);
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
