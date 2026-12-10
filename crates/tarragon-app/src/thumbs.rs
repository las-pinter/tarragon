//! Runs the pipeline for the open folder and keeps the gallery tiles in step.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::RgbaImage;
use tarragon_ui::gallery::Gallery;
use tarragon_ui::grid::{GridItem, TileError};
use tarragon_ui::texture_budget::GRID_BUDGET_BYTES;

use self::canvas::{CanvasResult, route};
use crate::feed::{Feed, Tiles};
use crate::pipeline::{Counters, Opened, Pipeline, PipelineError, Repaint, Results, ThumbError};
pub use exit::{ExitClear, ExitWait};
use handoff::Answer;
use work::Queued;
pub use work::{Work, WorkOutcome};

/// Results applied per frame. Every result is a 320 px image, so each costs
/// about the same, and a fixed count keeps the frame time steady and testable.
const RESULTS_PER_FRAME: usize = 16;

/// How often a running open checks for its answer when no repaint arrives.
const OPEN_POLL: Duration = Duration::from_millis(100);

impl Tiles for Gallery {
    type Texture = TextureHandle;

    fn contains(&self, key: &Path) -> bool {
        self.has_item(key)
    }

    fn set_texture(&mut self, key: &Path, texture: TextureHandle) -> bool {
        Self::set_texture(self, key, texture)
    }

    fn clear_texture(&mut self, key: &Path) {
        Self::clear_texture(self, key);
    }

    fn mark_failed(&mut self, key: &Path, error: TileError) -> bool {
        Self::mark_failed(self, key, error)
    }

    fn set_dimensions(&mut self, key: &Path, dimensions: (u32, u32)) {
        Self::set_dimensions(self, key, dimensions);
    }
}

/// What an open loads.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// The files of one folder, scanned from disk.
    Folder(PathBuf),
    /// Every stored row of the library.
    Library,
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Folder(folder) => write!(f, "{}", folder.display()),
            Self::Library => f.write_str("library"),
        }
    }
}

/// How the gallery stands toward the whole library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Library {
    /// The gallery holds a folder, and nobody asked for the library.
    Absent,
    /// Asked for; it waits for an idle pipeline.
    Wanted,
    /// The gallery holds the whole library.
    Loaded,
    /// The last library open failed. The caller asks again every frame, so
    /// this stops a retry loop; a new folder request or a folder open clears it.
    Failed,
}

/// Where the pipeline is.
enum Slot {
    /// Ready for a call.
    Idle(Pipeline),
    /// Inside the open thread.
    Opening {
        target: Target,
        done: Receiver<Answer<Result<Opened, PipelineError>>>,
    },
    /// Inside the work thread.
    Working {
        work: Work,
        done: Receiver<Answer<Result<WorkOutcome, String>>>,
    },
    /// Lost to a failed thread start, or taken at exit.
    Gone,
}

/// The thumbnail side of the app: one pipeline, retargeted to one folder at a time.
pub struct Thumbs {
    slot: Slot,
    results: Results,
    feed: Feed,
    /// The folder to open when the pipeline is idle. A newer request replaces it.
    pending: Option<PathBuf>,
    /// The work request to run when the pipeline is idle.
    queued: Option<Queued>,
    /// The answer of the last work, until the caller takes it.
    finished: Option<(Work, Result<WorkOutcome, String>)>,
    /// The folder the gallery shows. A failed open leaves it as it was.
    current: Option<PathBuf>,
    /// True when an open ended and the shell must learn `current`.
    changed: bool,
    /// How the gallery stands toward the whole library.
    library: Library,
    /// The visible revision last sent to the pipeline.
    synced: Option<u64>,
    /// True once the open is over, whether it worked or not.
    opened: bool,
    /// True once `loaded_once` has reported.
    announced: bool,
    /// When `grid_shown_once` reported, if it did.
    shown: Option<Instant>,
    started: Instant,
    repaint: Repaint,
    /// The live counts of the scan and the purge, read while the pipeline
    /// sits in a thread.
    counters: Arc<Counters>,
    /// The source paths the open canvas paints. Their results also go to the
    /// canvas sink; the gallery still gets its 320 copy.
    canvas_keys: HashSet<PathBuf>,
    /// The canvas results since the last take.
    canvas_results: Vec<CanvasResult>,
    /// The full-tier edge cap, shared with the cache and the renderer.
    edge_cap: Arc<AtomicU32>,
    /// The cache size cap in GiB that a session eviction keeps to.
    cap_gb: i64,
    /// The cache write count at the last eviction. A higher count, or none
    /// after the cap changed, makes an eviction due once the pipeline is quiet.
    evicted_at: Option<u64>,
}

impl Thumbs {
    /// Hold `pipeline` and open `folder` on the first frame, if there is one.
    /// The open waits for a frame so a window that never starts does no work.
    /// Without a folder the pipeline idles.
    #[must_use]
    pub fn new(
        pipeline: Pipeline,
        results: Results,
        folder: Option<PathBuf>,
        repaint: Repaint,
    ) -> Self {
        let counters = pipeline.counters();
        let edge_cap = pipeline.edge_cap_handle();
        Self {
            counters,
            edge_cap,
            slot: Slot::Idle(pipeline),
            results,
            feed: Feed::new(GRID_BUDGET_BYTES),
            pending: folder,
            queued: None,
            finished: None,
            current: None,
            changed: false,
            library: Library::Absent,
            synced: None,
            opened: false,
            announced: false,
            shown: None,
            started: Instant::now(),
            repaint,
            canvas_keys: HashSet::new(),
            canvas_results: Vec::new(),
            cap_gb: 0,
            evicted_at: Some(0),
        }
    }

    /// Store `cap` as the full-tier longest edge for the next render and cache
    /// write. A cap of zero is treated as one.
    pub fn set_edge_cap(&self, cap: u32) {
        self.edge_cap.store(cap.max(1), Ordering::Relaxed);
    }

    /// The full-tier edge cap the next render and cache write use.
    #[must_use]
    pub(crate) fn edge_cap(&self) -> u32 {
        self.edge_cap.load(Ordering::Relaxed).max(1)
    }

    /// Run before the gallery draws: start or finish the open, then apply a
    /// bounded batch of results.
    pub fn before_draw(&mut self, ctx: &Context, gallery: &mut Gallery) {
        self.finish_open(gallery);
        self.finish_work();
        self.queue_eviction();
        // Work goes before a waiting open, so the open sees the cache as work left it.
        self.start_work();
        if matches!(self.slot, Slot::Idle(_)) {
            if let Some(folder) = self.pending.take() {
                if self.library == Library::Wanted {
                    self.library = Library::Absent;
                }
                self.start_open(Target::Folder(folder));
            } else if self.library == Library::Wanted {
                self.library = Library::Absent;
                self.start_open(Target::Library);
            }
        }
        gallery.set_loading(self.is_opening());
        if matches!(self.slot, Slot::Opening { .. } | Slot::Working { .. }) {
            ctx.request_repaint_after(OPEN_POLL);
            return;
        }
        let batch = self.results.drain(RESULTS_PER_FRAME);
        if !batch.is_empty() {
            self.feed.keep_shown();
        }
        let full = batch.len() == RESULTS_PER_FRAME;
        for result in batch {
            let on_canvas = self.canvas_keys.contains(&result.key);
            let (canvas, feed) = route(result, on_canvas);
            if let Some(canvas) = canvas {
                self.canvas_results.push(canvas);
            }
            let name = feed.key.to_string_lossy().into_owned();
            self.feed.apply(gallery, feed, |image| {
                ctx.load_texture(name, color_image(image), TextureOptions::LINEAR)
            });
        }
        if full {
            ctx.request_repaint();
        }
    }

    /// Ask for another folder. The newest request wins: it waits until the
    /// running open is over, then opens. A request for the folder that is
    /// opening, or for the shown folder while nothing opens, cancels any
    /// waiting request and does nothing else. A request equal to the waiting
    /// one does nothing. The caller passes a normalized path. Without a
    /// pipeline nothing could take the request, so it is dropped; a kept
    /// request would hold the scan in the status bar for good.
    pub fn navigate(&mut self, folder: PathBuf) {
        if matches!(self.slot, Slot::Gone) {
            tracing::warn!("the pipeline is gone; {} cannot open", folder.display());
            return;
        }
        let settled = match &self.slot {
            Slot::Opening { target, .. } => {
                matches!(target, Target::Folder(opening) if opening == &folder)
            }
            _ => self.current.as_ref() == Some(&folder),
        };
        if settled {
            self.pending = None;
            return;
        }
        if self.pending.as_ref() == Some(&folder) {
            return;
        }
        self.pending = Some(folder);
        if self.library == Library::Failed {
            self.library = Library::Absent;
        }
        (self.repaint)();
    }

    /// True when no open runs and none waits.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_idle(&self) -> bool {
        self.pending.is_none()
            && self.library != Library::Wanted
            && self.queued.is_none()
            && !matches!(self.slot, Slot::Opening { .. } | Slot::Working { .. })
    }

    /// After an open ended, return the folder the gallery shows, once, so the
    /// caller can set the scope and the sidebar highlight. A failed open
    /// returns the old folder, which puts the highlight back.
    pub fn take_folder_change(&mut self) -> Option<PathBuf> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        self.current.clone()
    }

    /// Run after the gallery draws: when the painted tiles changed, tell the
    /// pipeline which ones to render first.
    pub fn after_draw(&mut self, gallery: &Gallery) {
        // While an open runs the pipeline is away; the next frame tries again.
        let Slot::Idle(pipeline) = &self.slot else {
            return;
        };
        let revision = gallery.visible_revision();
        let resync = self.feed.take_resync();
        if self.synced == Some(revision) && !resync {
            return;
        }
        let visible: HashSet<PathBuf> = gallery.visible_keys().map(Path::to_path_buf).collect();
        let again = self.feed.show(gallery.visible_keys());
        pipeline.reprioritise(&visible);
        if !again.is_empty() {
            pipeline.request(&again);
        }
        self.synced = Some(revision);
    }

    /// The error behind the error mark of `path`, if its tile shows one.
    #[must_use]
    pub fn failure(&self, path: &Path) -> Option<ThumbError> {
        self.feed.failure(path).cloned()
    }

    /// Render the failed files again. The retry reads the files, which can
    /// stall on a dead mount, so it runs on the work thread. It needs an idle
    /// pipeline and no waiting work: otherwise the call does nothing and the
    /// user clicks again.
    pub fn retry(&mut self, paths: &HashSet<PathBuf>) {
        if !matches!(self.slot, Slot::Idle(_)) || self.queued.is_some() {
            return;
        }
        self.queued = Some(work::Queued::Retry {
            keys: paths.clone(),
        });
        (self.repaint)();
    }

    /// The writer's store epoch. A change means new rows or color tags are
    /// committed.
    #[must_use]
    pub fn store_epoch(&self) -> u64 {
        self.results.store_epoch()
    }

    /// The generation current results carry. A change drops the canvas jobs
    /// that were in flight, so the canvas asks again.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.results.generation()
    }

    /// True when the pipeline sits idle and can take a canvas request now.
    #[must_use]
    pub fn pipeline_idle(&self) -> bool {
        matches!(self.slot, Slot::Idle(_))
    }

    /// True when the gallery holds the whole library.
    #[must_use]
    pub fn library_loaded(&self) -> bool {
        self.library == Library::Loaded
    }

    /// Ask for the whole library in the gallery. It does nothing while the
    /// library is loaded, asked for, or loading, or when the last open failed.
    /// A folder request goes first, and a later folder open drops the library
    /// again. Without a pipeline it does nothing, as [`Thumbs::navigate`].
    pub fn show_library(&mut self) {
        if matches!(self.slot, Slot::Gone) {
            tracing::warn!("the pipeline is gone; the library cannot open");
            return;
        }
        let loading = matches!(
            &self.slot,
            Slot::Opening {
                target: Target::Library,
                ..
            }
        );
        if self.library_loaded()
            || self.library == Library::Failed
            || self.library == Library::Wanted
            || loading
        {
            return;
        }
        self.library = Library::Wanted;
        (self.repaint)();
    }

    /// Stop the library from loading. A test that fills the gallery by hand
    /// uses it, so no render of a file that is not on disk shows an error.
    #[cfg(test)]
    pub(crate) fn skip_library(&mut self) {
        self.library = Library::Failed;
    }

    /// True once, in the first frame that ends with an opened folder's tiles
    /// in the grid. Tiles may still wait for their textures. Later calls
    /// return false.
    pub fn grid_shown_once(&mut self) -> bool {
        if self.shown.is_some() || self.current.is_none() {
            return false;
        }
        self.shown = Some(Instant::now());
        true
    }

    /// Once the folder is open and every tile has a texture or an error,
    /// return a one-line summary. Later calls return none.
    pub fn loaded_once(&mut self) -> Option<String> {
        if self.announced || !self.opened || !self.feed.all_settled() {
            return None;
        }
        self.announced = true;
        let (total, failed) = self.feed.counts();
        Some(format!(
            "{total} tiles settled, {failed} failed, after {:?}",
            self.started.elapsed()
        ))
    }

    /// How many grid textures are live now.
    pub fn live_textures(&self) -> usize {
        self.feed.live_textures()
    }

    /// Move the pipeline into a short-lived thread that loads `target`.
    fn start_open(&mut self, target: Target) {
        let Slot::Idle(pipeline) = std::mem::replace(&mut self.slot, Slot::Gone) else {
            tracing::warn!("an open is already running; ignoring {target}");
            return;
        };
        // The library shows no new folder, so a summary that was announced
        // stays. One still owed describes the tiles that the library swaps in,
        // so its clock restarts with them.
        if matches!(target, Target::Folder(_)) {
            // The open thread resets it too; this keeps the last scan's count
            // off the first frames.
            self.counters
                .found
                .store(0, std::sync::atomic::Ordering::Relaxed);
            self.announced = false;
            self.opened = false;
            self.started = Instant::now();
        } else if !self.announced {
            self.started = Instant::now();
        }
        let repaint = Arc::clone(&self.repaint);
        let job = target.clone();
        let spawned = handoff::spawn("tarragon-open", pipeline, repaint, move |pipeline| {
            // This stat runs here, not on the UI thread: a dead mount can stall it.
            match job {
                Target::Folder(folder) if folder.is_dir() => pipeline.open_folder(&folder),
                Target::Folder(_) => Err(PipelineError::NotAFolder),
                Target::Library => pipeline.open_library(),
            }
        });
        match spawned {
            Ok(done) => self.slot = Slot::Opening { target, done },
            Err(failed) => {
                tracing::error!("cannot start the open thread: {}", failed.error);
                if let Some(pipeline) = failed.pipeline {
                    self.slot = Slot::Idle(pipeline);
                }
                if matches!(target, Target::Folder(_)) {
                    self.opened = true;
                    self.changed = true;
                }
            }
        }
    }

    /// Take the answer of the open thread, when it is ready, and show the
    /// scanned files as placeholder tiles.
    fn finish_open(&mut self, gallery: &mut Gallery) {
        let Slot::Opening { target, done } = &self.slot else {
            return;
        };
        let answer = match done.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                tracing::error!("the open thread ended without an answer");
                if matches!(target, Target::Folder(_)) {
                    self.opened = true;
                    self.changed |= self.pending.is_none();
                } else {
                    self.library = Library::Failed;
                }
                self.slot = Slot::Gone;
                return;
            }
        };
        let Slot::Opening { target, .. } = std::mem::replace(&mut self.slot, Slot::Gone) else {
            return;
        };
        self.slot = Slot::Idle(answer.pipeline);
        let result = answer.result.unwrap_or(Err(PipelineError::Panicked));
        let folder = match target {
            Target::Folder(folder) => folder,
            Target::Library => {
                self.finish_library(gallery, result);
                return;
            }
        };
        // A newer request waits: the highlight already shows it, so do not
        // snap it back to this folder.
        let report = self.pending.is_none();
        match result {
            Ok(opened) => {
                let keys = opened.files.iter().map(|file| file.path.clone());
                self.feed.reset(opened.generation, keys);
                self.feed.set_color_keys(opened.color_keys);
                let items = opened
                    .files
                    .into_iter()
                    .map(|file| {
                        GridItem::new(file.path, file.mtime, None)
                            .with_meta(file.size, (file.width, file.height))
                    })
                    .collect();
                gallery.set_folder(Some(folder.clone()));
                gallery.set_items(items);
                self.current = Some(folder);
                if self.library != Library::Wanted {
                    self.library = Library::Absent;
                }
                self.synced = None;
                self.opened = true;
                self.changed |= report;
            }
            Err(error) => {
                tracing::error!("cannot open {}: {error}", folder.display());
                self.opened = true;
                self.changed |= report;
            }
        }
    }
}

impl Thumbs {
    /// Show every stored row. The folder, the highlight, and the summary stay
    /// as they are. A failed open leaves the gallery as it was.
    fn finish_library(&mut self, gallery: &mut Gallery, result: Result<Opened, PipelineError>) {
        match result {
            Ok(opened) => {
                // The open moved the pipeline generation; without the reset
                // the feed drops every result.
                let keys = opened.files.iter().map(|file| file.path.clone());
                self.feed.reset(opened.generation, keys);
                self.feed.set_color_keys(opened.color_keys);
                let items = opened
                    .files
                    .into_iter()
                    .map(|file| {
                        GridItem::new(file.path, file.mtime, None)
                            .with_meta(file.size, (file.width, file.height))
                    })
                    .collect();
                gallery.set_items(items);
                self.library = Library::Loaded;
                self.synced = None;
            }
            Err(error) => {
                tracing::error!("cannot open the library: {error}");
                self.library = Library::Failed;
            }
        }
    }
}

/// Convert a thumbnail to an egui image. The pixels are not premultiplied.
pub(crate) fn color_image(image: &RgbaImage) -> ColorImage {
    let size = [image.width() as usize, image.height() as usize];
    ColorImage::from_rgba_unmultiplied(size, image.as_raw())
}

mod canvas;
#[cfg(test)]
mod evict_tests;
mod exit;
mod handoff;
#[cfg(test)]
mod jobs_tests;
#[cfg(test)]
mod library_tests;
mod opening;
#[cfg(test)]
mod opening_tests;
#[cfg(test)]
mod retry_tests;
#[cfg(all(test, target_os = "linux"))]
mod scale_tests;
#[cfg(test)]
mod target_tests;
#[cfg(test)]
mod tests;
mod work;
#[cfg(test)]
mod work_tests;
