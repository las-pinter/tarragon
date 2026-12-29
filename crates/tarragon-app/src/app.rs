//! The running application and its eframe frame loop.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use eframe::egui::{Context, RawInput, TextureHandle, Ui, ViewportCommand};
use tarragon_cache::store::{CacheStore, FULL_EDGE_CAP};
use tarragon_db::Database;
use tarragon_db::settings::{SettingKey, SettingValue, Settings, SettingsError, WindowState};
use tarragon_ui::Shell;
use tarragon_ui::gallery::{Scope, scroll_offset};
use tarragon_ui::shell::{LogPanelEvents, LogView, Workspace};
use tarragon_ui::texture_budget::{CANVAS_BUDGET_BYTES, TextureBudget};

use crate::app_names::AppNames;
use crate::canvas::CanvasStore;
use crate::canvas::autosave::Autosave;
use crate::colorflag;
use crate::crashcard;
use crate::data_dir;
use crate::filtering;
use crate::folder_counts::FolderCounts;
use crate::instance::Guard;
use crate::links::Links;
use crate::logging::LogControl;
use crate::logging::ring::LogRing;
use crate::logview::LogCache;
use crate::perflog::{self, PerfLog};
use crate::pipeline::{Config, Pipeline, Repaint};
use crate::preview_feed::PreviewFeed;
use crate::preview_loader::PreviewLoader;
use crate::preview_source;
use crate::sidebar;
use crate::storewatch::StoreWatch;
use crate::tags;
use crate::thumbs::{ExitClear, ExitWait, Thumbs};
use crate::window;

use self::canvases::{CanvasTexture, OpenCanvas, StripState, read_override};
use self::open_button::OpenState;

/// How often the open Log panel looks for new lines. The ring cannot wake the
/// UI, and egui otherwise repaints only on input.
const LOG_REFRESH: Duration = Duration::from_millis(250);

/// The mosaic size when the `max_multi_preview` setting cannot be read.
const DEFAULT_MULTI_PREVIEW: usize = 9;

/// The cache cap in GiB when the `cache_size_cap_gb` setting cannot be read.
const DEFAULT_CACHE_CAP_GB: i64 = 20;

/// What the command line asked for.
pub struct Startup {
    /// The folder to open, or none for an empty window.
    pub folder: Option<PathBuf>,
    /// Close the window once every tile has a texture or an error. `main` sets
    /// it from the `TARRAGON_CLOSE_WHEN_LOADED` environment variable, which the
    /// smoke test uses.
    pub close_when_loaded: bool,
    /// Lets `main` wait for the pipeline after the window closes.
    pub exit_wait: ExitWait,
    /// The folder of the crash reports, or none when it is unknown.
    pub crash_dir: Option<PathBuf>,
    /// The perf log file, from `TARRAGON_PERF_LOG`, or none for no log.
    pub perf_log: Option<PathBuf>,
    /// Run the frame recorder after the load, from `TARRAGON_FRAME_RUN`.
    pub frame_run: bool,
}

/// The running application: one database, one window state, one shell.
pub struct App {
    /// The open database. The pipeline threads share it.
    db: Arc<Database>,
    /// The retained window state, including the sort mode.
    window_state: WindowState,
    /// The window frame and its gallery.
    shell: Shell,
    /// The in-memory log lines.
    ring: LogRing,
    /// The level switch.
    control: LogControl,
    /// The UI-side copy of the log lines.
    logs: LogCache,
    /// The Debug checkbox state.
    debug: bool,
    /// The single-instance guard. It stays alive as long as the app.
    guard: Option<Arc<Guard>>,
    /// The folder pipeline. It idles until a folder is opened.
    thumbs: Thumbs,
    /// The folder of the database file. No cache clear may delete it.
    data_root: PathBuf,
    /// The folder of the thumbnail cache.
    cache_root: PathBuf,
    /// The window context for worker threads, set once the window exists.
    repaint_ctx: Arc<OnceLock<Context>>,
    /// The image counts of the visible sidebar folders.
    folder_counts: FolderCounts,
    /// The Preview's open button for the selected file.
    open_button: OpenState,
    /// The `PATH` for the system opener, or none to inherit the process one.
    /// Tests point it at a stand-in so no real application starts.
    opener_path: Option<std::ffi::OsString>,
    /// Close the window when the grid is done.
    close_when_loaded: bool,
    /// Lets `main` wait for the pipeline after the window closes.
    exit_wait: ExitWait,
    /// The last selection revision the Preview tags were read for.
    seen_selection: u64,
    /// Limits how often a changed store epoch makes the app read again.
    store_watch: StoreWatch,
    /// The Preview textures and the plan for the selection.
    preview_feed: PreviewFeed<TextureHandle>,
    /// The thread that decodes Preview pictures. Dropping the app joins it.
    preview_loader: PreviewLoader,
    /// How many pictures the Preview mosaic shows at most, read once at start.
    max_multi_preview: usize,
    /// How many files the last Preview read selected.
    preview_total: usize,
    /// The folder of the crash reports.
    crash_dir: Option<PathBuf>,
    /// The report the crash card shows, until the user dismisses it.
    crash_path: Option<PathBuf>,
    /// What the grid menu handlers keep between frames.
    menu: menu::MenuState,
    /// The perf log, when one was asked for.
    perf: Option<PerfLog>,
    /// The canvas files: the managed folder and the external list.
    canvas_store: CanvasStore,
    /// The workspace the shell showed last frame.
    seen_workspace: Workspace,
    /// Whether the canvas list matches the store.
    canvas_rows_ready: bool,
    /// The open canvas and the file it came from.
    canvas: Option<OpenCanvas>,
    /// The canvas image textures, keyed by source path.
    canvas_textures: HashMap<PathBuf, CanvasTexture>,
    /// Source paths whose file is gone.
    canvas_missing: HashSet<PathBuf>,
    /// The canvas requests the pipeline has not answered.
    canvas_inflight: HashSet<PathBuf>,
    /// The canvas sources that failed to render, with their attempt count. A
    /// permanent failure counts as done; a transient one is tried again a
    /// few times.
    canvas_failed: HashMap<PathBuf, u8>,
    /// The canvas texture budget, keyed by source path.
    canvas_budget: TextureBudget<PathBuf>,
    /// The autosave timer for the open canvas.
    canvas_autosave: Autosave,
    /// The document revision the text and drawing rows were built from, or
    /// none when no canvas is open or the open document's rows have not been
    /// rebuilt yet.
    canvas_revision: Option<u64>,
    /// The pipeline generation the canvas requests were made under.
    canvas_generation: u64,
    /// The strip's folder and file list.
    canvas_strip: StripState,
    /// The item a relink dialog was opened for and its path then, or none.
    canvas_relink: Option<(usize, String)>,
    /// The selected canvas item indices, in ascending order.
    canvas_selection: Vec<usize>,
    /// The URL image cache and its download worker.
    canvas_links: Links,
    /// The export planned before the save dialog answered.
    canvas_export_pending: Option<canvases::export::Pending>,
    /// The running PNG export of the open canvas.
    canvas_export: Option<canvases::export::Job>,
    /// The look for a new version and its install.
    updates: updates::Updates,
    /// The drags of files out of the window.
    drag_out: drag_out::DragOut,
}

impl App {
    /// Open the database at `path`, apply the stored debug setting to the log
    /// level, restore the window state, and build the shell with the stored
    /// sort mode.
    ///
    /// # Errors
    ///
    /// Returns the database error when the file cannot open or initialize.
    /// Returns the settings error when the window state cannot be read.
    pub fn open(
        path: &Path,
        ring: LogRing,
        control: LogControl,
        guard: Option<Arc<Guard>>,
        startup: Startup,
    ) -> Result<Self, Box<dyn Error>> {
        let db = Database::open(path)?;
        db.initialize()?;
        let db = Arc::new(db);
        let settings = Settings::new(&db);
        let debug = debug_mode(&settings);
        control.set_debug(debug);
        let (window_state, repaired) = settings.window_state_repaired()?.unwrap_or_default();
        if repaired {
            tracing::warn!("the stored window state was invalid and was repaired");
        }
        let mut shell = Shell::new().with_sort_mode(window_state.sort_mode());
        filtering::init(shell.gallery_mut(), &db);
        colorflag::load(&mut shell, &db);
        // Log only the size: the stored text is not useful in a log line.
        if let Some(text) = &window_state.layout
            && !shell.restore_layout(text)
        {
            tracing::warn!(
                "the stored dock layout ({} bytes) is invalid and was ignored",
                text.len()
            );
        }
        // Normalize once, so the pipeline and the sidebar see the same path.
        let folder = startup.folder.as_deref().map(sidebar::normalize);
        let home = sidebar::home_dir();
        sidebar::init(&mut shell, &db, home.as_deref(), folder.as_deref());
        let repaint_ctx = Arc::new(OnceLock::new());
        let (mut thumbs, cache_root) = start_thumbs(path, &db, folder, &repaint_ctx)?;
        // Queued before any folder open, so the open sees the evicted cache.
        thumbs.upkeep_at_start(cache_cap_gb(&db));
        let preview_loader = PreviewLoader::new(repaint_of(&repaint_ctx))?;
        let folder_counts = FolderCounts::start(repaint_of(&repaint_ctx));
        let open_button = OpenState::new(AppNames::start(repaint_of(&repaint_ctx)));
        let max_multi_preview = max_multi_preview(&db);
        shell.preview_mut().set_max_multi_preview(max_multi_preview);
        let data_root = data_dir::data_root(path);
        let canvas_store = CanvasStore::new(&data_root, Arc::clone(&db));
        let canvas_links = Links::new(&data_root);
        let canvas_generation = thumbs.generation();
        let canvas_strip = StripState::with_picked(read_override(&db));
        let crash_path = startup
            .crash_dir
            .as_deref()
            .and_then(crashcard::newest_report)
            .map(|(path, report)| {
                shell.show_crash_report(report);
                path
            });
        let mut app = Self {
            db,
            window_state,
            shell,
            ring,
            control,
            logs: LogCache::default(),
            debug,
            guard,
            thumbs,
            data_root,
            cache_root,
            repaint_ctx,
            folder_counts,
            open_button,
            opener_path: None,
            close_when_loaded: startup.close_when_loaded,
            exit_wait: startup.exit_wait,
            seen_selection: 0,
            store_watch: StoreWatch::default(),
            preview_feed: PreviewFeed::new(),
            preview_loader,
            max_multi_preview,
            preview_total: 0,
            crash_dir: startup.crash_dir,
            crash_path,
            menu: menu::MenuState::default(),
            perf: PerfLog::new(startup.perf_log, startup.frame_run),
            canvas_store,
            seen_workspace: Workspace::Gallery,
            canvas_rows_ready: false,
            canvas: None,
            canvas_textures: HashMap::new(),
            canvas_missing: HashSet::new(),
            canvas_inflight: HashSet::new(),
            canvas_failed: HashMap::new(),
            canvas_budget: TextureBudget::new(CANVAS_BUDGET_BYTES),
            canvas_autosave: Autosave::new(),
            canvas_revision: None,
            canvas_generation,
            canvas_strip,
            canvas_relink: None,
            canvas_selection: Vec::new(),
            canvas_links,
            canvas_export_pending: None,
            canvas_export: None,
            updates: updates::Updates::default(),
            drag_out: drag_out::DragOut::default(),
        };
        // The tile menu offers the canvases before the Canvases view is
        // opened.
        app.refresh_canvas_rows();
        Ok(app)
    }

    /// Whether the window was maximized at the last exit. A fresh state reads
    /// as not maximized.
    pub fn maximized(&self) -> bool {
        self.window_state.maximized.unwrap_or(false)
    }

    /// Act on the sidebar events, then count and watch the folders the tree
    /// shows and hand it the counts that arrived.
    fn apply_sidebar(&mut self, ctx: &Context) {
        let handled = sidebar::handle_events(&mut self.shell, &self.db);
        if let Some(path) = handled.navigate {
            self.navigate(&path);
        }
        if handled.any {
            ctx.request_repaint();
        }
        if let Some(folders) = self.shell.sidebar_mut().take_visible_folders() {
            self.folder_counts.set_visible(&folders);
        }
        if self.folder_counts.apply(self.shell.sidebar_mut()) {
            ctx.request_repaint();
        }
        if self.open_button.poll() {
            self.show_open_buttons();
            ctx.request_repaint();
        }
    }

    /// Make an activate request repaint the window.
    ///
    /// The waker holds only the context, never the guard, so the guard can
    /// drop on any thread.
    pub fn install_waker(&self, ctx: &Context) {
        // A second call keeps the first context.
        let _ = self.repaint_ctx.set(ctx.clone());
        if let Some(guard) = &self.guard {
            let ctx = ctx.clone();
            guard.set_waker(move || ctx.request_repaint());
        }
    }

    /// Open another folder. The path is normalized here, once, so the
    /// pipeline, the gallery, and the sidebar see the same path.
    fn navigate(&mut self, path: &Path) {
        self.thumbs.navigate(sidebar::normalize(path));
    }

    /// While a frame run records, move the grid along its path.
    fn drive_scroll(&mut self, now: Instant) {
        let Some(elapsed) = self.perf.as_ref().and_then(|perf| perf.scroll_elapsed(now)) else {
            return;
        };
        let gallery = self.shell.gallery_mut();
        let (content, view) = gallery.scroll_extent();
        gallery.set_scroll_offset(scroll_offset(elapsed, content, view));
    }

    /// Persist a sort change to the window state, if one happened.
    ///
    /// # Errors
    ///
    /// Returns the settings error when the write fails.
    fn persist_sort_if_changed(&mut self) -> Result<(), SettingsError> {
        if let Some(mode) = self.shell.take_sort_changed() {
            self.window_state.set_sort_mode(mode);
            let settings = Settings::new(&self.db);
            settings.set_window_state_value(&self.window_state)?;
        }
        Ok(())
    }

    /// Act on what the user did in the Log panel.
    fn apply_log_events(&mut self, events: LogPanelEvents) {
        if events.clear {
            self.ring.clear();
            self.logs.clear();
        }
        if let Some(debug) = events.debug {
            self.debug = debug;
            self.control.set_debug(debug);
            let settings = Settings::new(&self.db);
            if let Err(error) = settings.set(SettingKey::DebugMode, SettingValue::Bool(debug)) {
                tracing::warn!("cannot save the debug setting: {error}");
            }
        }
    }

    /// Read the Preview and re-run an active filter when the writer committed
    /// since the last read, at most once per [`crate::storewatch::INTERVAL`].
    ///
    /// A change held back by the throttle schedules a repaint, so the poll
    /// runs again without input.
    fn watch_store(&mut self, ctx: &Context, epoch: u64, now: Instant) {
        if self.store_watch.poll(epoch, now) {
            tags::refresh_preview(&mut self.shell, &self.db);
            self.feed_preview();
            // An empty filter returns early, so no query runs without one.
            self.shell.gallery_mut().refresh_filter();
            ctx.request_repaint();
        } else if let Some(left) = self.store_watch.wait(epoch, now) {
            ctx.request_repaint_after(left);
        }
    }

    /// Read the selection from the database and plan its Preview pictures.
    /// An empty selection clears the details and the pictures.
    fn feed_preview(&mut self) {
        let selected = self.shell.selected_paths();
        self.open_button.select(&self.db, &selected);
        self.show_open_buttons();
        if selected.is_empty() {
            self.preview_total = 0;
            self.shell.preview_mut().set_meta(None);
            self.preview_feed.forget_all();
            return;
        }
        let source = preview_source::read(&self.db, &selected, self.max_multi_preview);
        self.preview_total = source.total;
        self.shell.preview_mut().set_meta(source.meta.clone());
        self.preview_feed.select(&source, &self.preview_loader);
    }

    /// The `full` tier clear for the exit, when the setting asks for it now.
    /// An unreadable setting clears nothing, because a delete needs a clear yes.
    fn exit_clear(&self) -> Option<ExitClear> {
        clear_flag(Settings::new(&self.db).get(SettingKey::ClearFullResOnExit)).then(|| ExitClear {
            cache_root: self.cache_root.clone(),
            data_root: self.data_root.clone(),
        })
    }

    /// Write the maximized flag, dock layout, and sort mode to the database.
    fn save_window_state(&mut self) {
        self.window_state.layout = Some(self.shell.layout_json());
        let settings = Settings::new(&self.db);
        if let Err(error) = settings.set_window_state_value(&self.window_state) {
            tracing::warn!("cannot save the window state: {error}");
        }
    }
}

/// Build the pipeline, and open `folder` on the first frame when there is one.
/// The cache sits where the `cache_dir` setting says, else beside the
/// database. The cache folder comes back with the pipeline.
fn start_thumbs(
    db_path: &Path,
    db: &Arc<Database>,
    folder: Option<PathBuf>,
    repaint_ctx: &Arc<OnceLock<Context>>,
) -> Result<(Thumbs, PathBuf), Box<dyn Error>> {
    let setting = Settings::new(db)
        .get(SettingKey::CacheDir)
        .unwrap_or_else(|error| {
            tracing::warn!("cannot read the cache folder setting: {error}");
            SettingValue::None
        });
    let cache_root = data_dir::cache_root(db_path, &setting);
    let cache = CacheStore::new(cache_root.clone())
        .with_edge_cap(Arc::new(AtomicU32::new(edge_cap_px(db))));
    let repaint = repaint_of(repaint_ctx);
    let config = Config::new(cache);
    let (pipeline, results) = Pipeline::new(config, Arc::clone(db), Arc::clone(&repaint))?;
    Ok((Thumbs::new(pipeline, results, folder, repaint), cache_root))
}

/// The debug setting. A failed read logs and gives false.
fn debug_mode(settings: &Settings<'_>) -> bool {
    match settings.get(SettingKey::DebugMode) {
        Ok(SettingValue::Bool(on)) => on,
        Ok(_) => false,
        Err(error) => {
            tracing::warn!("cannot read the debug setting: {error}");
            false
        }
    }
}

/// The `large_canvas_edge_cap_px` setting. The registry clamps it on read; a
/// failed read logs and gives the default.
fn edge_cap_px(db: &Database) -> u32 {
    match Settings::new(db).get(SettingKey::LargeCanvasEdgeCapPx) {
        Ok(SettingValue::Int(cap)) => u32::try_from(cap).unwrap_or(FULL_EDGE_CAP),
        Ok(_) => FULL_EDGE_CAP,
        Err(error) => {
            tracing::warn!("cannot read the full-tier edge cap: {error}");
            FULL_EDGE_CAP
        }
    }
}

/// The `cache_size_cap_gb` setting. A failed read logs and gives the default.
fn cache_cap_gb(db: &Database) -> i64 {
    cap_or_default(Settings::new(db).get(SettingKey::CacheSizeCapGb))
}

/// The cap in GiB from a setting read. Any other value or a failed read gives
/// the default.
fn cap_or_default<E: std::fmt::Display>(read: Result<SettingValue, E>) -> i64 {
    match read {
        Ok(SettingValue::Int(cap)) => cap,
        Ok(_) => DEFAULT_CACHE_CAP_GB,
        Err(error) => {
            tracing::warn!("cannot read the cache size cap: {error}");
            DEFAULT_CACHE_CAP_GB
        }
    }
}

/// Whether a setting read says to clear the `full` tier. Only a clear true
/// does; any other value or a failed read clears nothing.
fn clear_flag<E: std::fmt::Display>(read: Result<SettingValue, E>) -> bool {
    match read {
        Ok(SettingValue::Bool(on)) => on,
        Ok(_) => false,
        Err(error) => {
            tracing::warn!("cannot read the clear on exit setting: {error}");
            false
        }
    }
}

/// A callback that repaints the window once it exists.
fn repaint_of(repaint_ctx: &Arc<OnceLock<Context>>) -> Repaint {
    let ctx = Arc::clone(repaint_ctx);
    // Before the window exists there is nothing to repaint.
    Arc::new(move || {
        if let Some(ctx) = ctx.get() {
            ctx.request_repaint();
        }
    })
}

/// The `max_multi_preview` setting. A failed read logs and gives the default.
fn max_multi_preview(db: &Database) -> usize {
    match Settings::new(db).get(SettingKey::MaxMultiPreview) {
        Ok(SettingValue::Int(cap)) => usize::try_from(cap).unwrap_or(DEFAULT_MULTI_PREVIEW),
        Ok(_) => DEFAULT_MULTI_PREVIEW,
        Err(error) => {
            tracing::warn!("cannot read the multi preview setting: {error}");
            DEFAULT_MULTI_PREVIEW
        }
    }
}

impl eframe::App for App {
    // A minimized or hidden window runs no `ui`, but eframe still calls this,
    // so the activate request is taken here and only here.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if let Some(folder) = self.guard.as_deref().and_then(Guard::take_open_request) {
            let folder = sidebar::normalize(&folder);
            sidebar::add_folder_root(&mut self.shell, &folder);
            self.navigate(&folder);
        }
        window::raise_if_requested(ctx, self.guard.as_deref());
    }

    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.follow_drags(ctx, input);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.window_state.maximized = ctx
            .input(|input| window::maximized_from(input.viewport(), self.window_state.maximized));

        // Pull before the draw and hold no lock during it, so a line logged
        // mid-frame cannot deadlock.
        if self.shell.log_visible() {
            self.logs.pull(&self.ring);
            ctx.request_repaint_after(LOG_REFRESH);
        }
        self.thumbs.before_draw(&ctx, self.shell.gallery_mut());
        // An open ended: the scope and the highlight follow the shown folder.
        if let Some(folder) = self.thumbs.take_folder_change() {
            self.shell.set_folder(Some(folder));
        }
        self.sync_busy();
        self.show_failure();
        let source = self.logs.source();
        let view = LogView {
            source: &source,
            debug: self.debug,
        };
        let events = self.shell.show_with_log(ui, &view);
        self.sync_canvases(&ctx);
        self.apply_crash_events();
        let revision = self.shell.selection_revision();
        if tags::selection_changed(&mut self.seen_selection, revision) {
            tags::refresh_preview(&mut self.shell, &self.db);
            self.feed_preview();
            self.show_failure();
            // The Preview was drawn before the refresh; egui repaints only on input.
            ctx.request_repaint();
        }
        let preview = self.shell.preview_mut();
        let total = self.preview_total;
        if self
            .preview_feed
            .poll(&ctx, &self.preview_loader, preview, total)
        {
            ctx.request_repaint();
        }
        // The folder open replaced the items, so a library reload follows it.
        if self.shell.gallery_mut().scope() == Scope::All {
            self.thumbs.show_library();
        }
        self.apply_log_events(events);
        self.apply_menu_events(&ctx);
        self.apply_prefs_events(&ctx);
        self.apply_updates(&ctx);
        self.apply_sidebar(&ctx);
        let events = self.shell.take_preview_events();
        self.apply_card_events(&ctx, &events);
        self.apply_open_request();
        self.apply_drag_request(&ctx);
        if tags::apply_preview_events(&mut self.shell, &self.db, events) {
            ctx.request_repaint();
        }
        if tags::apply_manager_events(&mut self.shell, &self.db) {
            ctx.request_repaint();
        }
        self.watch_store(&ctx, self.thumbs.store_epoch(), Instant::now());
        if filtering::update(self.shell.gallery_mut(), &self.db) {
            ctx.request_repaint();
        }
        self.thumbs.after_draw(self.shell.gallery_mut());
        // Both users share the one-shot report of the load.
        let loaded = (self.close_when_loaded || self.perf.is_some())
            .then(|| self.thumbs.loaded_once())
            .flatten();
        if self.close_when_loaded
            && let Some(summary) = &loaded
        {
            tracing::info!("{summary}");
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let shown = self.perf.is_some() && self.thumbs.grid_shown_once();
        if let Some(perf) = &mut self.perf {
            let size = ctx.content_rect().size();
            let now = Instant::now();
            let (renderer, session) = perflog::window_facts(frame);
            let step = perf.frame(&perflog::Frame {
                now,
                window: [size.x, size.y],
                renderer,
                session,
                shown,
                loaded: loaded.is_some(),
                textures: self.thumbs.live_textures(),
                scroll_y: self.shell.gallery_mut().scroll_y(),
            });
            self.drive_scroll(now);
            match step {
                perflog::Step::Idle => {}
                perflog::Step::Wait(left) => ctx.request_repaint_after(left),
                perflog::Step::Repaint => ctx.request_repaint(),
                perflog::Step::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }

        if let Err(error) = self.persist_sort_if_changed() {
            tracing::error!("cannot save the window state: {error}");
        }
    }

    // The argument exists because the eframe `glow` feature is on.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_drags();
        self.save_window_state();
        // The clipboard handle must not outlive the app; on X11 the drop of
        // the last handle offers a copied list to a clipboard manager.
        crate::clipboard::shutdown();
        let exit = self.exit_clear();
        self.thumbs.shutdown(&self.exit_wait, exit);
    }
}

mod busy;
mod canvases;
mod card;
mod crash;
#[cfg(test)]
mod crash_tests;
mod drag_out;
#[cfg(test)]
mod exit_tests;
#[cfg(test)]
mod failure_tests;
#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod library_tests;
mod menu;
mod open;
mod open_button;
mod prefs;
#[cfg(test)]
mod prefs_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tests;
// The installed copy that these tests update exists only on Linux.
#[cfg(all(test, target_os = "linux"))]
mod update_tests;
mod updates;
