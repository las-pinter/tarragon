//! Canvas textures: the tier requests, the uploads, and the rows the board
//! paints.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{ColorImage, Context, Rect, TextureOptions, pos2, vec2};
use tarragon_canvas::{ImageSource, Item, ItemKind, Transform};
use tarragon_core::tier::Tier;
use tarragon_ui::canvas::{CanvasImageRow, RowStatus};
use tarragon_ui::shell::Workspace;
use tarragon_ui::texture_budget::{CANVAS_BUDGET_BYTES, TextureBudget};

use super::{App, CanvasTexture};
use crate::links::LinkState;
use crate::pipeline::ErrorKind;

/// The canvas requests the pipeline may hold at once. A full-tier image is
/// much larger than a thumbnail, so a few in flight keep the board sharp
/// without filling the result channel.
const IN_FLIGHT_LIMIT: usize = 3;
/// How many times a transient failure is tried again before the item waits
/// for the canvas to reopen.
const RETRY_LIMIT: u8 = 3;
/// The room around the visible scene whose items still load, as a fraction of
/// the visible size. The URL downloads use the same room.
pub(super) const VISIBLE_MARGIN: f32 = 0.5;

impl App {
    /// The visible scene with the loading margin around it.
    pub(crate) fn visible_with_margin(&self) -> Rect {
        let visible = self.shell.canvas().visible_scene();
        visible.expand2(visible.size() * VISIBLE_MARGIN)
    }
    /// Drop the textures of the previous canvas; the next one asks for its own.
    pub(super) fn reset_canvas_textures(&mut self) {
        self.canvas_textures.clear();
        self.canvas_budget = TextureBudget::new(CANVAS_BUDGET_BYTES);
        self.canvas_inflight.clear();
    }

    /// Upload the canvas results the pipeline finished.
    pub(super) fn take_canvas_results(&mut self, ctx: &Context) {
        let results = self.thumbs.take_canvas_results();
        if results.is_empty() {
            return;
        }
        for result in results {
            self.canvas_inflight.remove(&result.key);
            let key = result.key;
            let dimensions = result.dimensions;
            let image = match result.image {
                Ok(image) => image,
                Err(error) => {
                    tracing::warn!(
                        "cannot show the canvas image {}: {}",
                        key.display(),
                        error.message
                    );
                    if error.kind == ErrorKind::Io {
                        self.canvas_missing.insert(key.clone());
                    }
                    let tries = self.canvas_failed.entry(key).or_insert(0);
                    *tries = if error.kind.is_permanent() {
                        RETRY_LIMIT
                    } else {
                        tries.saturating_add(1)
                    };
                    continue;
                }
            };
            self.canvas_failed.remove(&key);
            if !takes_over(
                self.canvas_textures.get(&key).map(|texture| texture.tier),
                result.tier,
            ) {
                continue;
            }
            let bytes = image.width() as usize * image.height() as usize * 4;
            let name = format!("canvas-{}-{}", result.tier.as_str(), key.to_string_lossy());
            let color = ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            );
            let handle = ctx.load_texture(name, color, TextureOptions::LINEAR);
            self.canvas_textures.insert(
                key.clone(),
                CanvasTexture {
                    handle,
                    tier: result.tier,
                },
            );
            for evicted in self.canvas_budget.insert(key.clone(), bytes) {
                self.canvas_textures.remove(&evicted);
            }
            self.fit_links_for_path(&key, dimensions);
        }
        ctx.request_repaint();
    }

    /// Ask the pipeline for the tier each visible image needs, up to
    /// [`IN_FLIGHT_LIMIT`] at once. It runs only while the pipeline is idle,
    /// so an open or a purge never makes the frame loop stat every image.
    pub(super) fn request_canvas_textures(&mut self, ctx: &Context) {
        if self.shell.workspace() != Workspace::Canvases || !self.thumbs.pipeline_idle() {
            return;
        }
        // The tier follows physical pixels, so a scaled display gets the
        // sharper tier it shows.
        let scale = self.shell.canvas().zoom() * ctx.pixels_per_point();
        let visible = self.visible_with_margin();
        let strip_visible = self.shell.canvas().visible_strip_paths().clone();
        // One entry per path, at the highest tier any part of the view wants.
        let mut wanted: HashMap<PathBuf, Tier> = HashMap::new();
        if let Some(open) = &self.canvas {
            for item in &open.document.canvas().items {
                let path = match &item.kind {
                    ItemKind::Image {
                        source: ImageSource::Path { path },
                    } => PathBuf::from(path),
                    // A URL image renders from its cached file, once one is
                    // downloaded.
                    ItemKind::Image {
                        source: ImageSource::Url { url },
                    } => match self.canvas_links.state(url) {
                        LinkState::Ready(downloaded) if downloaded.path.is_file() => {
                            downloaded.path
                        }
                        _ => continue,
                    },
                    _ => continue,
                };
                if !item_bounds(item).intersects(visible) {
                    continue;
                }
                let target = wanted_tier(item, scale);
                if self
                    .canvas_textures
                    .get(&path)
                    .is_some_and(|texture| texture.tier >= target)
                {
                    continue;
                }
                if self.canvas_inflight.contains(&path)
                    || self.canvas_missing.contains(&path)
                    || self
                        .canvas_failed
                        .get(&path)
                        .is_some_and(|tries| *tries >= RETRY_LIMIT)
                {
                    continue;
                }
                if !path.is_file() {
                    self.canvas_missing.insert(path);
                    continue;
                }
                let has_texture = self.canvas_textures.contains_key(&path);
                let tier = first_ask(target, has_texture);
                wanted
                    .entry(path)
                    .and_modify(|wanted| *wanted = (*wanted).max(tier))
                    .or_insert(tier);
            }
        }
        // The strip loads its 320 tier even with no canvas open.
        for path in strip_visible {
            if self
                .canvas_textures
                .get(&path)
                .is_some_and(|texture| texture.tier >= Tier::Thumb320)
            {
                continue;
            }
            if self.canvas_inflight.contains(&path)
                || self.canvas_missing.contains(&path)
                || self
                    .canvas_failed
                    .get(&path)
                    .is_some_and(|tries| *tries >= RETRY_LIMIT)
            {
                continue;
            }
            wanted
                .entry(path)
                .and_modify(|wanted| *wanted = (*wanted).max(Tier::Thumb320))
                .or_insert(Tier::Thumb320);
        }
        for (path, tier) in wanted {
            if self.canvas_inflight.len() >= IN_FLIGHT_LIMIT {
                break;
            }
            if self.thumbs.request_canvas(path.clone(), tier) {
                self.canvas_inflight.insert(path);
            } else {
                // The pipeline is idle and the file is there, so it refused
                // the job; asking again would refuse the same way.
                self.canvas_failed.insert(path, RETRY_LIMIT);
            }
        }
    }

    /// Hand the board the image rows it paints, and tell the thumbnail side
    /// which paths belong to the canvas. Only a visible image keeps its
    /// texture hot, so the budget drops off-screen ones first.
    pub(super) fn publish_canvas_images(&mut self) {
        let strip_visible = self.shell.canvas().visible_strip_paths().clone();
        let Some(open) = &self.canvas else {
            self.shell.canvas_mut().set_images(Vec::new());
            let mut keys = strip_visible;
            keys.extend(self.canvas_inflight.iter().cloned());
            self.thumbs.set_canvas_keys(keys);
            return;
        };
        let on_canvas = self.shell.workspace() == Workspace::Canvases;
        let visible = self.visible_with_margin();
        let mut rows = Vec::new();
        let mut keys = HashSet::new();
        for (index, item) in open.document.canvas().items.iter().enumerate() {
            let ItemKind::Image { source } = &item.kind else {
                continue;
            };
            let (path, url, state) = match source {
                ImageSource::Path { path } => (PathBuf::from(path), None, None),
                ImageSource::Url { url } => {
                    let state = self.canvas_links.state(url);
                    let path = match &state {
                        LinkState::Ready(downloaded) => downloaded.path.clone(),
                        _ => PathBuf::new(),
                    };
                    (path, Some(url.clone()), Some(state))
                }
            };
            let [x, y] = item.transform.pos;
            let [width, height] = item.transform.size;
            let show = on_canvas && item_bounds(item).intersects(visible);
            let texture = self.canvas_textures.get(&path).map(|texture| {
                if show {
                    self.canvas_budget.touch(&path);
                }
                texture.handle.clone()
            });
            if !path.as_os_str().is_empty() {
                keys.insert(path.clone());
            }
            let status = if matches!(state, Some(LinkState::Failed(_))) {
                RowStatus::Failed
            } else if !path.as_os_str().is_empty() && self.canvas_missing.contains(&path) {
                RowStatus::Missing
            } else if matches!(state, Some(LinkState::Downloading | LinkState::Missing)) {
                RowStatus::Pending
            } else if self
                .canvas_failed
                .get(&path)
                .is_some_and(|tries| *tries >= RETRY_LIMIT)
            {
                RowStatus::Failed
            } else {
                RowStatus::Ready
            };
            rows.push(CanvasImageRow {
                item: index,
                status,
                locked: item.locked,
                path,
                url,
                rect: Rect::from_min_size(pos2(x, y), vec2(width, height)),
                rotation: item.transform.rotation,
                uv: row_uv(&item.transform),
                texture,
            });
        }
        self.shell.canvas_mut().set_images(rows);
        // A result can arrive for a path whose row is already gone; the strip
        // cells and the in-flight set still name it.
        keys.extend(strip_visible);
        keys.extend(self.canvas_inflight.iter().cloned());
        self.thumbs.set_canvas_keys(keys);
    }
}

/// Whether a tier that arrived replaces the texture already uploaded. A
/// higher tier wins; a lower or equal one that arrives later is dropped.
fn takes_over(existing: Option<Tier>, incoming: Tier) -> bool {
    existing.is_none_or(|tier| tier < incoming)
}

/// The tier to ask for first: the 320 image when the item needs more, so the
/// board paints at once and the sharper tier follows.
fn first_ask(target: Tier, has_texture: bool) -> Tier {
    if !has_texture && target > Tier::Thumb320 {
        Tier::Thumb320
    } else {
        target
    }
}

/// The tier an image item needs at `scale`, in physical pixels per scene
/// point: the tier whose pixel limit covers the item's longest side, after
/// the magnification a crop adds.
pub(super) fn wanted_tier(item: &Item, scale: f32) -> Tier {
    let [width, height] = item.transform.size;
    let (width, height) = match item.transform.crop {
        Some(crop) => (width / crop.width.max(0.01), height / crop.height.max(0.01)),
        None => (width, height),
    };
    let longest = width.abs().max(height.abs()) * scale;
    if longest <= 320.0 {
        Tier::Thumb320
    } else if longest <= 1024.0 {
        Tier::Preview1024
    } else {
        Tier::Full
    }
}

/// The box an item covers on the board, turned with the item.
pub(super) fn item_bounds(item: &Item) -> Rect {
    let [x, y] = item.transform.pos;
    let [width, height] = item.transform.size;
    let center = pos2(x + width / 2.0, y + height / 2.0);
    let radius = width.hypot(height) / 2.0;
    Rect::from_center_size(center, vec2(2.0 * radius, 2.0 * radius))
}

/// The texture UVs for an item: its crop window, with a flipped axis
/// reversed so the display mirrors.
pub(super) fn row_uv(transform: &Transform) -> Rect {
    let (x, y, width, height) = match transform.crop {
        Some(crop) => (crop.x, crop.y, crop.width, crop.height),
        None => (0.0, 0.0, 1.0, 1.0),
    };
    let (left, right) = if transform.flip_h {
        (x + width, x)
    } else {
        (x, x + width)
    };
    let (top, bottom) = if transform.flip_v {
        (y + height, y)
    } else {
        (y, y + height)
    };
    Rect::from_min_max(pos2(left, top), pos2(right, bottom))
}

#[cfg(test)]
mod tests {
    use eframe::egui::{Rect, pos2};
    use tarragon_canvas::{Crop, ImageSource, Item, ItemKind, Transform};
    use tarragon_core::tier::Tier;

    use super::{first_ask, row_uv, takes_over, wanted_tier};

    fn image(size: [f32; 2]) -> Item {
        Item {
            transform: Transform::new([0.0, 0.0], size),
            locked: false,
            kind: ItemKind::Image {
                source: ImageSource::Path {
                    path: "/refs/art.png".to_owned(),
                },
            },
        }
    }

    #[test]
    fn the_wanted_tier_follows_the_on_screen_longest_side() {
        let item = image([200.0, 100.0]);
        assert_eq!(wanted_tier(&item, 1.0), Tier::Thumb320);
        assert_eq!(wanted_tier(&item, 1.5), Tier::Thumb320);
        assert_eq!(wanted_tier(&item, 2.0), Tier::Preview1024);
        assert_eq!(wanted_tier(&item, 5.0), Tier::Preview1024);
        assert_eq!(wanted_tier(&item, 6.0), Tier::Full);

        let tall = image([100.0, 800.0]);
        assert_eq!(wanted_tier(&tall, 0.25), Tier::Thumb320);
        assert_eq!(wanted_tier(&tall, 0.5), Tier::Preview1024);
    }

    #[test]
    fn the_first_ask_of_a_missing_texture_is_the_320_tier() {
        assert_eq!(first_ask(Tier::Thumb320, false), Tier::Thumb320);
        assert_eq!(first_ask(Tier::Preview1024, false), Tier::Thumb320);
        assert_eq!(first_ask(Tier::Full, false), Tier::Thumb320);
        assert_eq!(first_ask(Tier::Preview1024, true), Tier::Preview1024);
        assert_eq!(first_ask(Tier::Full, true), Tier::Full);
    }

    #[test]
    fn the_higher_tier_wins_whichever_arrives_last() {
        assert!(takes_over(None, Tier::Thumb320));
        assert!(takes_over(Some(Tier::Thumb320), Tier::Preview1024));
        assert!(!takes_over(Some(Tier::Preview1024), Tier::Thumb320));
        assert!(!takes_over(Some(Tier::Preview1024), Tier::Preview1024));
        assert!(takes_over(Some(Tier::Preview1024), Tier::Full));
    }

    #[test]
    fn a_crop_raises_the_tier_the_magnified_region_needs() {
        let mut item = image([200.0, 200.0]);
        assert_eq!(wanted_tier(&item, 2.0), Tier::Preview1024);

        item.transform.crop = Some(Crop {
            x: 0.0,
            y: 0.0,
            width: 0.25,
            height: 0.25,
        });
        // A quarter-width crop shows the region at four times the size.
        assert_eq!(wanted_tier(&item, 2.0), Tier::Full);
        assert_eq!(wanted_tier(&item, 0.25), Tier::Thumb320);
        assert_eq!(wanted_tier(&item, 1.0), Tier::Preview1024);
    }

    #[test]
    fn the_row_uv_is_the_crop_window_mirrored_for_a_flip() {
        let mut transform = Transform::new([0.0, 0.0], [100.0, 80.0]);
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        assert_eq!(row_uv(&transform), full);

        transform.crop = Some(Crop {
            x: 0.125,
            y: 0.125,
            width: 0.25,
            height: 0.25,
        });
        assert_eq!(
            row_uv(&transform),
            Rect::from_min_max(pos2(0.125, 0.125), pos2(0.375, 0.375))
        );

        transform.flip_h = true;
        assert_eq!(
            row_uv(&transform),
            Rect::from_min_max(pos2(0.375, 0.125), pos2(0.125, 0.375))
        );

        transform.flip_v = true;
        assert_eq!(
            row_uv(&transform),
            Rect::from_min_max(pos2(0.375, 0.375), pos2(0.125, 0.125))
        );
    }
}
