//! The drops that put images on the canvas: the shared drop grid, the aspect
//! lookup, and the append under the content.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::Context;

use tarragon_canvas::{Document, ImageSource, Item, ItemKind, Placement, Transform, drop_grid};
use tarragon_core::format::is_supported;
use tarragon_core::path_key::path_key;
use tarragon_db::Database;
use tarragon_ui::canvas::SaveState;

use crate::app::App;

/// The aspect a file with no known size is dropped with.
const UNKNOWN_ASPECT: f32 = 1.0;
/// The gap between the canvas content and a grid appended under it, in scene
/// points.
const APPEND_GAP: f32 = 24.0;

impl App {
    /// Put the dropped files on the open canvas in a tidy grid at `at`. With
    /// no canvas open, a drop that holds an image creates one first.
    /// Returns whether any file could be placed.
    pub(crate) fn drop_images(&mut self, ctx: &Context, at: [f32; 2], paths: Vec<PathBuf>) -> bool {
        if self.canvas.is_none() && paths.iter().any(|path| placeable(path)) {
            self.create_canvas(ctx);
        }
        let Some((files, aspects)) = self.files_and_aspects(paths) else {
            return false;
        };
        let placements = drop_grid(at, &aspects);
        self.place_images(&files, &placements)
    }

    /// Add the files to the open canvas in a tidy grid under its content.
    /// Returns whether any file could be placed.
    pub(crate) fn append_images(&mut self, paths: Vec<PathBuf>) -> bool {
        let Some((files, aspects)) = self.files_and_aspects(paths) else {
            return false;
        };
        // Place the grid at the origin, then move its top edge under the
        // content.
        let mut placements = drop_grid([0.0, 0.0], &aspects);
        let top = placements
            .iter()
            .map(|placement| placement.pos[1])
            .fold(f32::INFINITY, f32::min);
        let bottom = self
            .canvas
            .as_ref()
            .map_or(0.0, |open| content_bottom(&open.document));
        let shift = bottom + APPEND_GAP - top;
        for placement in &mut placements {
            placement.pos[1] += shift;
        }
        self.place_images(&files, &placements)
    }

    /// The supported files among `paths` and their aspects, or none when no
    /// canvas is open or no file can be placed.
    fn files_and_aspects(&self, paths: Vec<PathBuf>) -> Option<(Vec<PathBuf>, Vec<f32>)> {
        // No canvas open means no place for the files, and no header reads.
        self.canvas.as_ref()?;
        let files: Vec<PathBuf> = paths.into_iter().filter(|path| placeable(path)).collect();
        if files.is_empty() {
            return None;
        }
        let aspects: Vec<f32> = files.iter().map(|path| aspect_of(&self.db, path)).collect();
        Some((files, aspects))
    }

    /// Put the files on the open canvas at `placements` as one undo step.
    fn place_images(&mut self, files: &[PathBuf], placements: &[Placement]) -> bool {
        let Some(open) = &mut self.canvas else {
            return false;
        };
        add_images(&mut open.document, files, placements);
        self.canvas_autosave.mark(Instant::now());
        self.shell.canvas_mut().set_save_state(SaveState::Unsaved);
        true
    }
}

/// Whether `path` is an image file a canvas can hold. A path that is not
/// UTF-8 cannot be stored in a canvas.
fn placeable(path: &Path) -> bool {
    path.is_file() && path.to_str().is_some() && is_supported(path)
}

/// The lowest edge of the canvas content, in scene points. A rotated item
/// counts by its unrotated frame, so its turned corner can reach lower.
fn content_bottom(document: &Document) -> f32 {
    document
        .canvas()
        .items
        .iter()
        .map(|item| {
            let [_, y] = item.transform.pos;
            let [_, height] = item.transform.size;
            y + height
        })
        .fold(0.0, f32::max)
}

/// The width over height of a source file, from its row or its header.
fn aspect_of(db: &Database, path: &Path) -> f32 {
    if let Ok(Some(row)) = db.thumbnail(&path_key(path))
        && row.width > 0
        && row.height > 0
    {
        return aspect_of_size(row.width, row.height);
    }
    image::image_dimensions(path).map_or(UNKNOWN_ASPECT, |(width, height)| {
        aspect_of_size(width, height)
    })
}

/// The width over height of a pixel size.
#[expect(
    clippy::cast_precision_loss,
    reason = "an image side is far below the f32 mantissa limit"
)]
pub(in crate::app::canvases) fn aspect_of_size(width: u32, height: u32) -> f32 {
    if height == 0 {
        UNKNOWN_ASPECT
    } else {
        width as f32 / height as f32
    }
}

/// Put one image item per file on the canvas at the dropped placements.
fn add_images(document: &mut Document, files: &[PathBuf], placements: &[Placement]) {
    document.edit(|canvas| {
        for (file, placement) in files.iter().zip(placements) {
            let Some(text) = file.to_str() else {
                continue;
            };
            canvas.items.push(Item {
                transform: Transform::new(placement.pos, placement.size),
                locked: false,
                kind: ItemKind::Image {
                    source: ImageSource::Path {
                        path: text.to_owned(),
                    },
                },
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use tarragon_canvas::{Canvas, Document, ImageSource, Item, ItemKind, Transform};

    use super::{APPEND_GAP, add_images};

    /// A non-UTF-8 file name cannot be stored in a canvas, so it is skipped.
    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_utf8_puts_no_item() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let mut document = Document::new(Canvas::default());
        let files = [
            PathBuf::from(OsString::from_vec(b"/refs/\xff.png".to_vec())),
            PathBuf::from("/refs/two.png"),
        ];
        let placements = tarragon_canvas::drop_grid([0.0, 0.0], &[1.0, 1.0]);
        add_images(&mut document, &files, &placements);

        let items = &document.canvas().items;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].transform.pos, placements[1].pos);
    }

    #[test]
    fn dropped_images_land_on_the_grid() {
        let mut document = Document::new(Canvas::default());
        let files = [
            PathBuf::from("/refs/one.png"),
            PathBuf::from("/refs/two.png"),
        ];
        let placements = tarragon_canvas::drop_grid([10.0, 20.0], &[2.0, 1.0]);
        add_images(&mut document, &files, &placements);

        let items = &document.canvas().items;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].transform.pos, placements[0].pos);
        assert_eq!(items[0].transform.size, placements[0].size);
        assert_eq!(items[1].transform.pos, placements[1].pos);
    }

    #[test]
    fn the_gallery_adds_images_to_a_canvas_and_switches_to_it() {
        use tarragon_ui::canvas::SaveState;
        use tarragon_ui::shell::Workspace;

        use crate::app::preview_tests::Rig;

        let mut rig = Rig::new(&[], &[], 1);
        let source = rig.dir.0.join("added.png");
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
        rig.app.save_open_canvas(&rig.ctx);
        rig.app.shell.set_workspace(Workspace::Gallery);

        rig.app
            .add_to_canvas(&rig.ctx, &canvas, vec![source.clone()]);

        assert_eq!(rig.app.shell.workspace(), Workspace::Canvases);
        assert_eq!(rig.app.shell.canvas().save_state(), SaveState::Saved);
        assert!(
            !rig.app.canvas_autosave.is_pending(),
            "the explicit save leaves no debounced write"
        );
        assert_eq!(
            rig.app.canvas.as_ref().expect("the canvas stays open").path,
            canvas,
            "the target canvas stays selected"
        );
        let saved = rig
            .app
            .canvas_store
            .load(&canvas)
            .expect("the canvas saved");
        let items = &saved.canvas().items;
        assert_eq!(items.len(), 1, "the image reached the stored canvas");
        // The grid sits under the content, 24 points below its edge.
        assert_eq!(items[0].transform.pos, [0.0, APPEND_GAP]);
        let ItemKind::Image {
            source: ImageSource::Path { path },
        } = &items[0].kind
        else {
            panic!("the added item is an image");
        };
        assert_eq!(path, &source.to_string_lossy());
    }

    #[test]
    fn an_appended_grid_starts_below_the_content() {
        use crate::app::preview_tests::Rig;

        let mut rig = Rig::new(&[], &[], 1);
        let source = rig.dir.0.join("added.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 160, 90, 255]))
            .save(&source)
            .expect("write the image");
        rig.app.create_canvas(&rig.ctx);
        {
            let open = rig.app.canvas.as_mut().expect("the canvas opens");
            open.document.edit(|canvas| {
                canvas.items.push(Item {
                    transform: Transform::new([0.0, 300.0], [100.0, 160.0]),
                    locked: false,
                    kind: ItemKind::Image {
                        source: ImageSource::Path {
                            path: "/refs/first.png".to_owned(),
                        },
                    },
                });
            });
        }

        assert!(rig.app.append_images(vec![source]));

        let items = &rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas stays open")
            .document
            .canvas()
            .items;
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[1].transform.pos[1],
            300.0 + 160.0 + APPEND_GAP,
            "the grid starts one gap under the content"
        );
    }

    /// A file dropped from the desktop reaches the open canvas.
    #[test]
    fn a_dropped_file_lands_on_the_canvas() {
        #[derive(Debug)]
        struct Dropped(PathBuf);

        impl eframe::egui::DroppedFile for Dropped {
            fn path(&self) -> &Path {
                &self.0
            }

            fn bytes(&self) -> Result<Vec<u8>, String> {
                Ok(Vec::new())
            }
        }

        use std::sync::Arc;

        use eframe::egui::{Event, Pos2, RawInput, Rect, vec2};
        use tarragon_ui::shell::Workspace;

        use crate::app::preview_tests::Rig;

        let mut rig = Rig::new(&[], &[], 1);
        let source = rig.dir.0.join("dropped.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 60, 40, 255]))
            .save(&source)
            .expect("write the image");
        rig.app.create_canvas(&rig.ctx);
        assert!(rig.app.canvas.is_some(), "the new canvas opens");
        rig.app.shell.set_workspace(Workspace::Canvases);
        // The frame records the board area the drop point maps through.
        rig.frame(Vec::new());

        let at = Pos2::new(700.0, 500.0);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 1100.0))),
            events: vec![Event::PointerMoved(at)],
            dropped_files: vec![Arc::new(Dropped(source.clone()))],
            ..Default::default()
        };
        rig.frame_input(input);

        let document = &rig
            .app
            .canvas
            .as_ref()
            .expect("the canvas stays open")
            .document;
        let items = &document.canvas().items;
        assert_eq!(items.len(), 1, "the drop puts one image on the canvas");
        let ItemKind::Image {
            source: ImageSource::Path { path },
        } = &items[0].kind
        else {
            panic!("the drop puts an image item on the canvas");
        };
        assert_eq!(path, &source.to_string_lossy());
    }

    #[test]
    fn a_drop_with_no_canvas_open_creates_one_and_places_the_image() {
        use crate::app::preview_tests::Rig;

        let mut rig = Rig::new(&[], &[], 1);
        let source = rig.dir.0.join("first.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 160, 90, 255]))
            .save(&source)
            .expect("write the image");

        let placed = rig
            .app
            .drop_images(&rig.ctx, [10.0, 20.0], vec![source.clone()]);

        assert!(placed);
        let open = rig.app.canvas.as_ref().expect("a canvas was created");
        assert_eq!(
            open.path.file_stem().and_then(|stem| stem.to_str()),
            Some("Canvas")
        );
        assert_eq!(open.document.canvas().items.len(), 1);
    }

    #[test]
    fn a_drop_of_no_image_with_no_canvas_open_creates_none() {
        use crate::app::preview_tests::Rig;

        let mut rig = Rig::new(&[], &[], 1);
        let text = rig.dir.0.join("notes.txt");
        std::fs::write(&text, b"not an image").expect("write the file");

        let placed = rig.app.drop_images(&rig.ctx, [0.0, 0.0], vec![text]);

        assert!(!placed);
        assert!(rig.app.canvas.is_none());
        assert!(
            rig.app.canvas_store.list().expect("list").is_empty(),
            "no canvas file was made"
        );
    }
}
