//! The canvas image strip: its folder, its file listing, and its thumbnails.
//! The drops that put images on the board live in `strip::drop`.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui::Context;
use tarragon_core::format::is_supported;
use tarragon_core::path_key::path_key;
use tarragon_db::Database;
use tarragon_ui::canvas::StripItem;

use super::App;
use crate::sidebar;

pub(super) mod drop;

/// The settings key that holds the picked strip folder. Empty or absent means
/// the strip follows the Gallery.
pub(super) const KEY: &str = "canvas_strip_folder";
/// The most files one strip listing keeps.
const LIST_LIMIT: usize = 1000;

/// The picked strip folder from the settings, or none.
pub(crate) fn read_override(db: &Database) -> Option<PathBuf> {
    db.setting(KEY)
        .ok()
        .flatten()
        .filter(|text| !text.is_empty())
        .map(PathBuf::from)
}

/// The strip's folder state.
#[derive(Default)]
pub(crate) struct StripState {
    /// The picked folder, or none while the strip follows the Gallery.
    pub(super) picked: Option<PathBuf>,
    /// The folder the current list is for, or is being read for.
    pub(super) shown: Option<PathBuf>,
    /// The listed source files.
    pub(super) paths: Vec<PathBuf>,
    /// A running listing and the folder it reads.
    pub(super) listing: Option<(PathBuf, Receiver<Vec<PathBuf>>)>,
}

impl StripState {
    /// A fresh strip state with the folder the settings hold, if any.
    pub(crate) fn with_picked(picked: Option<PathBuf>) -> Self {
        Self {
            picked,
            ..Self::default()
        }
    }
}

impl App {
    /// Keep the strip's folder, listing, and thumbnails in step with the
    /// Gallery and the Canvases workspace.
    pub(super) fn sync_canvas_strip(&mut self, ctx: &Context) {
        let wanted = self
            .canvas_strip
            .picked
            .clone()
            .or_else(|| self.shell.gallery().folder().map(Path::to_path_buf));
        self.shell
            .canvas_mut()
            .set_strip_folder(wanted.clone(), self.canvas_strip.picked.is_some());
        if self.canvas_strip.shown != wanted {
            self.canvas_strip.shown.clone_from(&wanted);
            self.canvas_strip.paths.clear();
            self.canvas_strip.listing =
                wanted.map(|folder| (folder.clone(), spawn_listing(folder, ctx.clone())));
            // The list lands after the view drew, and the empty list needs a
            // frame to leave the screen.
            ctx.request_repaint();
        }
        self.take_strip_listing(ctx);
        self.publish_strip();
    }

    /// Take the finished listing, when its folder is still the wanted one.
    fn take_strip_listing(&mut self, ctx: &Context) {
        let Some((folder, listing)) = &self.canvas_strip.listing else {
            return;
        };
        let folder = folder.clone();
        match listing.try_recv() {
            Ok(paths) => {
                if self.canvas_strip.shown.as_ref() == Some(&folder) {
                    self.canvas_strip.paths = paths;
                }
                self.canvas_strip.listing = None;
                // The paths land after the view drew, so the strip needs a
                // frame to show them.
                ctx.request_repaint();
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                tracing::warn!("the strip listing of {} ended", folder.display());
                self.canvas_strip.listing = None;
            }
        }
    }

    /// Hand the strip its rows and keep its visible textures hot.
    fn publish_strip(&mut self) {
        let visible = self.shell.canvas().visible_strip_paths();
        let items: Vec<StripItem> = self
            .canvas_strip
            .paths
            .iter()
            .map(|path| {
                let texture = self.canvas_textures.get(path).map(|texture| {
                    if visible.contains(path) {
                        self.canvas_budget.touch(path);
                    }
                    texture.handle.clone()
                });
                StripItem {
                    path: path.clone(),
                    texture,
                }
            })
            .collect();
        self.shell.canvas_mut().set_strip(items);
    }

    /// Pick the strip's folder, or follow the Gallery again with `None`.
    pub(crate) fn set_strip_folder(&mut self, folder: Option<PathBuf>) {
        let folder = folder.map(|path| sidebar::normalize(&path));
        let text = folder.as_deref().map_or_else(String::new, path_key);
        if let Err(error) = self.db.set_setting(KEY, &text) {
            tracing::warn!("cannot save the strip folder: {error}");
            return;
        }
        self.canvas_strip.picked = folder;
        self.canvas_strip.shown = None;
        // The old list belongs to the old folder; a follow with no Gallery
        // folder may never relist, so clear it here.
        self.canvas_strip.paths.clear();
        self.canvas_strip.listing = None;
    }
}

/// List the supported image files of `folder` on a thread, sorted by file
/// name, at most [`LIST_LIMIT`] of them.
fn spawn_listing(folder: PathBuf, ctx: Context) -> Receiver<Vec<PathBuf>> {
    let (sender, receiver) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("tarragon-strip".to_owned())
        .spawn(move || {
            let paths = list_images(&folder);
            let _ = sender.send(paths);
            ctx.request_repaint();
        });
    if let Err(error) = spawned {
        tracing::warn!("cannot start the strip listing thread: {error}");
    }
    receiver
}

/// The supported image files of `folder`, sorted by file name.
fn list_images(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_supported(path))
        .collect();
    paths.sort_by(|left, right| left.file_name().cmp(&right.file_name()));
    paths.truncate(LIST_LIMIT);
    paths
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{list_images, read_override};

    /// A temporary folder that removes itself on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "trg-canvas-strip-{}-{}",
                tarragon_core::testing::run_tag(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).expect("create the temp dir");
            Self(dir)
        }

        fn take(&self, name: &str) {
            std::fs::write(self.0.join(name), b"x").expect("write a file");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_listing_keeps_supported_images_in_name_order() {
        let dir = TempDir::new();
        dir.take("b.png");
        dir.take("a.psd");
        dir.take("notes.txt");

        let names: Vec<String> = list_images(&dir.0)
            .into_iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.psd", "b.png"]);
    }

    #[test]
    fn the_listing_stops_at_its_limit() {
        use super::LIST_LIMIT;

        let dir = TempDir::new();
        for index in 0..=LIST_LIMIT {
            dir.take(&format!("{index:04}.png"));
        }
        assert_eq!(list_images(&dir.0).len(), LIST_LIMIT);
    }

    #[test]
    fn the_strip_folder_follows_the_gallery_or_the_pick() {
        use crate::app::preview_tests::Rig;

        let mut rig = Rig::new(&[], &[], 1);
        let gallery = rig.dir.0.join("gallery");
        let picked = rig.dir.0.join("picked");
        std::fs::create_dir_all(&gallery).expect("create the gallery folder");
        std::fs::create_dir_all(&picked).expect("create the picked folder");

        rig.app.shell.set_folder(Some(gallery));
        rig.app.sync_canvas_strip(&rig.ctx);
        assert_eq!(
            rig.app.canvas_strip.shown.as_deref(),
            rig.app.shell.gallery().folder(),
            "with no pick the strip follows the Gallery"
        );

        rig.app.set_strip_folder(Some(picked.clone()));
        rig.app.sync_canvas_strip(&rig.ctx);
        assert_eq!(
            rig.app.canvas_strip.shown.as_deref(),
            Some(picked.as_path()),
            "the pick becomes the strip folder"
        );
        assert_eq!(
            read_override(&rig.app.db),
            Some(picked.clone()),
            "the pick is stored"
        );

        rig.app.canvas_strip.paths = vec![picked.join("one.png")];
        rig.app.set_strip_folder(None);
        assert!(
            rig.app.canvas_strip.paths.is_empty(),
            "the pick's list goes with the pick"
        );
        rig.app.sync_canvas_strip(&rig.ctx);
        assert_eq!(
            rig.app.canvas_strip.shown.as_deref(),
            rig.app.shell.gallery().folder(),
            "following the Gallery again"
        );
        assert_eq!(read_override(&rig.app.db), None, "the pick is cleared");

        // With no Gallery folder, following again must leave no cells either.
        rig.app.shell.set_folder(None);
        rig.app.set_strip_folder(Some(picked));
        rig.app.canvas_strip.paths = vec![PathBuf::from("/stale/one.png")];
        rig.app.set_strip_folder(None);
        rig.app.sync_canvas_strip(&rig.ctx);
        assert!(rig.app.canvas_strip.paths.is_empty(), "no stale cells");
        assert_eq!(rig.app.canvas_strip.shown, None);
    }
}
