//! The app side of an export: the plan, the save dialog, the worker, and the
//! answer it sends back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

use eframe::egui::{Context, Rect, pos2, vec2};
use tarragon_cache::store::CacheStore;
use tarragon_canvas::{ImageSource, Item, ItemKind};
use tarragon_core::tier::Tier;
use tarragon_ui::canvas::{TextKind, ink_color, scene_font};

use super::{Pending, Scene, SceneImage, SceneItem, Stop, export_name, scene_bounds};
use crate::app::App;
use crate::app::canvases::textures::{row_uv, wanted_tier};
use crate::app::prefs::ask_save_dialog;
use crate::links::LinkState;
use crate::picker::Purpose;

/// How often the app checks a running export while it waits.
pub(super) const EXPORT_POLL: std::time::Duration = std::time::Duration::from_millis(100);

impl App {
    /// Plan the export and ask where its file goes.
    pub(crate) fn begin_canvas_export(&mut self, ctx: &Context, scale: f32) {
        if self.canvas_export.is_some() || self.canvas_export_pending.is_some() {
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
            self.canvas_export_pending = Some(Pending {
                scene,
                edge_cap: self.thumbs.edge_cap(),
            });
        }
    }

    /// Compose the planned scene into the file the dialog answered.
    pub(crate) fn start_canvas_export(&mut self, ctx: &Context, destination: PathBuf) {
        let Some(pending) = self.canvas_export_pending.take() else {
            return;
        };
        let Pending { scene, edge_cap } = pending;
        let (tx, rx) = mpsc::channel();
        let worker_ctx = ctx.clone();
        let spawned = thread::Builder::new()
            .name("tarragon-canvas-export".into())
            .spawn(move || {
                let answer = super::render::export(&scene, &worker_ctx, &destination, edge_cap);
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
            Err(mpsc::TryRecvError::Disconnected) => {
                self.canvas_export = None;
                tracing::warn!("cannot export the canvas: the worker stopped without an answer");
                self.export_notice(ctx, "Cannot export the canvas");
                return;
            }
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
            Err(failure) => {
                tracing::warn!("cannot export the canvas to {failure}");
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
    pub(super) fn export_scene(&mut self, scale: f32) -> Result<Scene, Stop> {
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
                    source: self.export_source(item, source, scale, &mut uuids),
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

    /// The file an image item paints from: the cache tier the export scale
    /// needs, else its source file when that still reads.
    fn export_source(
        &mut self,
        item: &Item,
        source: &ImageSource,
        scale: f32,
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
        Some(
            self.cached_tier_file(&path, item, scale, uuids)
                .unwrap_or(path),
        )
    }

    /// The cache tier file stored for `path` that the scale needs, falling
    /// upward to a sharper tier when that one is absent, then to the sharpest
    /// smaller one, and never creating a folder id. `uuids` remembers the id
    /// of each folder in the plan.
    fn cached_tier_file(
        &self,
        path: &Path,
        item: &Item,
        scale: f32,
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
        let wanted = wanted_tier(item, scale);
        let cache = CacheStore::new(self.cache_root.clone());
        let sharper = Tier::ALL.into_iter().filter(|tier| *tier >= wanted);
        let smaller = Tier::ALL
            .iter()
            .rev()
            .copied()
            .filter(|tier| *tier < wanted);
        for tier in sharper.chain(smaller) {
            if let Ok(Some(entry)) = cache.find_entry(&folder, &uuid, name, tier) {
                return Some(entry.path(tier).to_path_buf());
            }
        }
        None
    }
}
