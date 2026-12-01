//! PNG export of the open board.
//!
//! The export plans the items once, before the save dialog opens, so the file
//! holds what the user saw when they chose a scale. The plan is composed on a
//! worker thread: images come from the best cache tier, text from the egui
//! font atlas, and the drawings are rasterized here.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

mod render;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use eframe::egui::{Color32, Context, Pos2, Rect, pos2, vec2};
use tarragon_cache::store::CacheStore;
use tarragon_canvas::{ImageSource, Ink, ItemKind};
use tarragon_core::tier::Tier;
use tarragon_ui::canvas::{TextKind, head_length, scene_font};
use tarragon_ui::tokens;

use super::textures::row_uv;
use crate::app::App;
use crate::app::prefs::ask_save_dialog;
use crate::links::LinkState;
use crate::picker::Purpose;

/// The most pixels one export may compose. A larger board at that scale is
/// refused with a notice instead of exhausting memory.
const MAX_PIXELS: u64 = 32_000_000;
/// How often the app checks a running export while it waits.
const EXPORT_POLL: std::time::Duration = std::time::Duration::from_millis(100);
/// The extension of an exported file.
const EXTENSION: &str = "png";

/// The reason an export cannot start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    /// No canvas is open.
    NoCanvas,
    /// The chosen items hold nothing to paint.
    Empty,
    /// The board at this scale would hold too many pixels.
    TooLarge,
}

impl Stop {
    /// The notice line for this stop.
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::NoCanvas => "Open a canvas to export it",
            Self::Empty => "Nothing to export",
            Self::TooLarge => "The board is too large at this scale",
        }
    }
}

/// One planned image and the file its pixels come from.
pub(super) struct SceneImage {
    /// The frame before rotation, in scene points.
    pub(super) rect: Rect,
    /// Clockwise rotation about the frame centre, in radians.
    pub(super) rotation: f32,
    /// The crop window with the flips applied, as fractions of the source.
    pub(super) uv: Rect,
    /// The stored file, or none while the item has no readable source.
    pub(super) source: Option<PathBuf>,
}

/// One item the export paints, in scene points and document order.
pub(super) enum SceneItem {
    /// A picture, or its placeholder when `source` is none.
    Image(SceneImage),
    /// A text label.
    Text {
        /// The frame before rotation.
        rect: Rect,
        /// The text.
        text: String,
        /// The font size in scene points.
        points: f32,
        /// The text colour.
        ink: Color32,
    },
    /// A sticky note.
    Sticky {
        /// The frame.
        rect: Rect,
        /// The note text.
        text: String,
        /// The text colour and the tint of the note.
        ink: Color32,
    },
    /// A pen stroke.
    Stroke {
        /// The stroke colour.
        ink: Color32,
        /// The width in scene points.
        width: f32,
        /// The points in scene coordinates.
        points: Vec<[f32; 2]>,
    },
    /// An arrow between two scene points.
    Arrow {
        /// The arrow colour.
        ink: Color32,
        /// The width in scene points.
        width: f32,
        /// The tail.
        from: [f32; 2],
        /// The head.
        to: [f32; 2],
    },
    /// A line between two scene points.
    Line {
        /// The line colour.
        ink: Color32,
        /// The width in scene points.
        width: f32,
        /// One end.
        from: [f32; 2],
        /// The other end.
        to: [f32; 2],
    },
    /// A rectangle outline.
    Rect {
        /// The outline colour.
        ink: Color32,
        /// The outline width in scene points.
        width: f32,
        /// The frame.
        rect: Rect,
    },
}

/// The items and the scene box an export composes, at its scale.
pub(super) struct Scene {
    /// The items in document order.
    pub(super) items: Vec<SceneItem>,
    /// The scene box the image covers.
    pub(super) bounds: Rect,
    /// The image pixels per scene point.
    pub(super) scale: f32,
}

impl Scene {
    /// The image size in pixels.
    pub(super) fn pixel_size(&self) -> (u32, u32) {
        let width = (self.bounds.width() * self.scale).ceil().max(1.0);
        let height = (self.bounds.height() * self.scale).ceil().max(1.0);
        (width as u32, height as u32)
    }

    /// Whether the image size stays within [`MAX_PIXELS`].
    pub(super) fn within_cap(&self) -> bool {
        let (width, height) = self.pixel_size();
        u64::from(width) * u64::from(height) <= MAX_PIXELS
    }

    /// Map a scene point into image pixels.
    pub(super) fn to_pixels(&self, point: Pos2) -> Pos2 {
        pos2(
            (point.x - self.bounds.min.x) * self.scale,
            (point.y - self.bounds.min.y) * self.scale,
        )
    }
}

/// The export planned before the save dialog opened.
pub(crate) struct Pending {
    scene: Scene,
}

/// The running export's answer.
pub(crate) type Job = Receiver<Result<PathBuf, String>>;

impl App {
    /// Plan the export and ask where its file goes.
    pub(crate) fn begin_canvas_export(&mut self, ctx: &Context, scale: f32) {
        if self.canvas_export.is_some() {
            self.export_notice(ctx, "An export is already running");
            return;
        }
        let scene = match self.export_scene(scale) {
            Ok(scene) if scene.within_cap() => scene,
            Ok(_) => {
                self.export_notice(ctx, Stop::TooLarge.message());
                return;
            }
            Err(stop) => {
                self.export_notice(ctx, stop.message());
                return;
            }
        };
        let Some(open) = &self.canvas else {
            return;
        };
        let start = open.path.parent().map(Path::to_path_buf);
        let name = export_name(&open.path);
        if ask_save_dialog(ctx, Purpose::CanvasExport, start, name) {
            self.canvas_export_pending = Some(Pending { scene });
        }
    }

    /// Compose the planned scene into the file the dialog answered.
    pub(crate) fn start_canvas_export(&mut self, ctx: &Context, destination: PathBuf) {
        let Some(pending) = self.canvas_export_pending.take() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let worker_ctx = ctx.clone();
        let spawned = thread::Builder::new()
            .name("tarragon-canvas-export".into())
            .spawn(move || {
                let answer = render::export(&pending.scene, &worker_ctx, &destination);
                // The app may be gone by now; a lost answer is fine.
                let _ = tx.send(answer);
            });
        match spawned {
            Ok(_) => self.canvas_export = Some(rx),
            Err(error) => {
                tracing::warn!("cannot start the export thread: {error}");
                self.export_notice(ctx, "Cannot export the canvas");
            }
        }
        ctx.request_repaint();
    }

    /// Report a finished export once.
    pub(crate) fn poll_canvas_export(&mut self, ctx: &Context) {
        let Some(job) = &self.canvas_export else {
            return;
        };
        let answer = match job.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => {
                // The worker sends no repaint, so the frame that reports the
                // answer is asked for here.
                ctx.request_repaint_after(EXPORT_POLL);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err("The export stopped".to_owned()),
        };
        self.canvas_export = None;
        match answer {
            Ok(path) => {
                let name = path.file_name().map_or_else(
                    || "the image".to_owned(),
                    |name| name.to_string_lossy().into_owned(),
                );
                self.export_notice(ctx, &format!("Exported {name}"));
            }
            Err(reason) => {
                tracing::warn!("cannot export the canvas: {reason}");
                self.export_notice(ctx, "Cannot export the canvas");
            }
        }
        ctx.request_repaint();
    }

    /// Show `message` in the Canvases notice line.
    fn export_notice(&mut self, ctx: &Context, message: &str) {
        self.shell.canvas_mut().set_notice(Some(message.to_owned()));
        ctx.request_repaint();
    }

    /// Plan the items the export paints: the selection when there is one,
    /// else the whole board.
    fn export_scene(&mut self, scale: f32) -> Result<Scene, Stop> {
        let Some(open) = &self.canvas else {
            return Err(Stop::NoCanvas);
        };
        let selected = self.canvas_selection.clone();
        let canvas = open.document.canvas().clone();
        // One folder id lookup per folder, not per image.
        let mut uuids = HashMap::new();
        let mut items = Vec::new();
        for (index, item) in canvas.items.iter().enumerate() {
            if !selected.is_empty() && !selected.contains(&index) {
                continue;
            }
            let transform = &item.transform;
            let rect = Rect::from_min_size(
                pos2(transform.pos[0], transform.pos[1]),
                vec2(transform.size[0], transform.size[1]),
            );
            let scene_item = match &item.kind {
                ItemKind::Image { source } => SceneItem::Image(SceneImage {
                    rect,
                    rotation: transform.rotation,
                    uv: row_uv(transform),
                    source: self.export_source(source, &mut uuids),
                }),
                ItemKind::Text { text, size, ink } => SceneItem::Text {
                    rect,
                    text: text.clone(),
                    points: scene_font(TextKind::Text(*size)),
                    ink: ink_color(*ink),
                },
                ItemKind::Sticky { text, ink } => SceneItem::Sticky {
                    rect,
                    text: text.clone(),
                    ink: ink_color(*ink),
                },
                ItemKind::Stroke { ink, width, points } => SceneItem::Stroke {
                    ink: ink_color(*ink),
                    width: *width,
                    points: points.clone(),
                },
                ItemKind::Arrow {
                    ink,
                    width,
                    from,
                    to,
                } => SceneItem::Arrow {
                    ink: ink_color(*ink),
                    width: *width,
                    from: *from,
                    to: *to,
                },
                ItemKind::Line {
                    ink,
                    width,
                    from,
                    to,
                } => SceneItem::Line {
                    ink: ink_color(*ink),
                    width: *width,
                    from: *from,
                    to: *to,
                },
                ItemKind::Rect { ink, width } => SceneItem::Rect {
                    ink: ink_color(*ink),
                    width: *width,
                    rect,
                },
            };
            items.push(scene_item);
        }
        let bounds = scene_bounds(&items).ok_or(Stop::Empty)?;
        Ok(Scene {
            items,
            bounds,
            scale,
        })
    }

    /// The file an image item paints from: its best cache tier, else its
    /// source file when that still reads.
    fn export_source(
        &mut self,
        source: &ImageSource,
        uuids: &mut HashMap<String, Option<String>>,
    ) -> Option<PathBuf> {
        let path = match source {
            ImageSource::Path { path } => PathBuf::from(path),
            ImageSource::Url { url } => match self.canvas_links.state(url) {
                LinkState::Ready(downloaded) => downloaded.path,
                _ => return None,
            },
        };
        if !path.is_file() {
            return None;
        }
        Some(self.cached_tier_file(&path, uuids).unwrap_or(path))
    }

    /// The largest cache tier file stored for `path`, without creating a
    /// folder id. `uuids` remembers the id of each folder in the plan.
    fn cached_tier_file(
        &self,
        path: &Path,
        uuids: &mut HashMap<String, Option<String>>,
    ) -> Option<PathBuf> {
        let name = path.file_name()?.to_str()?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let key = tarragon_core::path_key::path_key(parent);
        let uuid = uuids
            .entry(key.clone())
            .or_insert_with(|| self.db.folder_uuid(&key).ok().flatten())
            .clone()?;
        let folder = parent.file_name().map_or_else(
            || "root".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let cache = CacheStore::new(self.cache_root.clone());
        for tier in [Tier::Full, Tier::Preview1024, Tier::Thumb320] {
            if let Ok(Some(entry)) = cache.find_entry(&folder, &uuid, name, tier) {
                return Some(entry.path(tier).to_path_buf());
            }
        }
        None
    }
}

/// The scene box every item occupies, or none when nothing paints.
pub(super) fn scene_bounds(items: &[SceneItem]) -> Option<Rect> {
    let mut bounds = Rect::NOTHING;
    for item in items {
        let frame = match item {
            SceneItem::Image(image) => turned_bounds(image.rect, image.rotation),
            SceneItem::Text { rect, .. } | SceneItem::Sticky { rect, .. } => *rect,
            SceneItem::Stroke { points, width, .. } => points_bounds(points).expand(width / 2.0),
            SceneItem::Arrow {
                from, to, width, ..
            } => Rect::from_two_pos(scene_point(*from), scene_point(*to))
                .expand(head_length(*width) + width / 2.0),
            SceneItem::Line {
                from, to, width, ..
            } => Rect::from_two_pos(scene_point(*from), scene_point(*to)).expand(width / 2.0),
            SceneItem::Rect { rect, width, .. } => rect.expand(width / 2.0),
        };
        if frame.is_positive() {
            bounds = bounds.union(frame);
        }
    }
    bounds.is_positive().then_some(bounds)
}

/// The box a frame turned about its centre occupies.
fn turned_bounds(rect: Rect, rotation: f32) -> Rect {
    if rotation == 0.0 {
        return rect;
    }
    let center = rect.center();
    let (sin, cos) = rotation.sin_cos();
    let turned = |point: Pos2| {
        let delta = point - center;
        pos2(
            center.x + delta.x * cos - delta.y * sin,
            center.y + delta.x * sin + delta.y * cos,
        )
    };
    Rect::from_points(&[
        turned(rect.left_top()),
        turned(rect.right_top()),
        turned(rect.right_bottom()),
        turned(rect.left_bottom()),
    ])
}

/// The box a stroke's points occupy.
fn points_bounds(points: &[[f32; 2]]) -> Rect {
    let Some(first) = points.first() else {
        return Rect::NOTHING;
    };
    let mut min = scene_point(*first);
    let mut max = min;
    for point in points {
        min.x = min.x.min(point[0]);
        min.y = min.y.min(point[1]);
        max.x = max.x.max(point[0]);
        max.y = max.y.max(point[1]);
    }
    Rect::from_min_max(min, max)
}

/// A scene point as a board position.
pub(super) fn scene_point(point: [f32; 2]) -> Pos2 {
    pos2(point[0], point[1])
}

/// The colour of an item ink.
pub(super) fn ink_color(ink: Ink) -> Color32 {
    let [red, green, blue, alpha] = ink.rgba;
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// The suggested file name of the export of `canvas`.
fn export_name(canvas: &Path) -> String {
    let stem = canvas.file_stem().map_or_else(
        || "canvas".to_owned(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    format!("{stem}.{EXTENSION}")
}

/// The board colour behind the items.
pub(super) const BACKGROUND: Color32 = tokens::BG_PRIMARY;
