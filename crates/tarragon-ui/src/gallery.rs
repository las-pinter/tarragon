//! Gallery strip and virtual grid.
//!
//! The strip holds the header, the info row, and the filter bar; the search
//! field lives in the top bar and the jobs in the status bar. The grid paints
//! the visible items. [`Gallery::set_items`] sorts the items; the scope and
//! name filters run when a filter input changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::Ui;
use tarragon_core::filter_bar::FilterBar;
use tarragon_core::filter_state::{FilterScope, FilterState};
use tarragon_core::sorting::SortMode;

use crate::filter_bar::Shown;
use crate::grid::{
    GridItem, Scroll, ScrollInfo, Selection, VirtualGrid, items_in_order, metrics_for,
};
use crate::tag_manager::TagManager;
pub use crate::tag_manager::{TagManagerEvent, TagRow};
use crate::tokens;
pub use context_menu::GridMenuEvent;
pub use drag::DragRequest;
pub use empty::EmptyKind;
use keys::Debouncer;
pub use scroll::scroll_offset;
pub use view::Scope;

mod context_menu;
mod delete_dialog;
mod drag;
mod empty;
mod header;
mod info;
mod keys;
mod loading;
mod manager;
mod notice;
mod open;
mod rename_dialog;
mod scroll;
mod selected;
pub(crate) mod strip;
mod tag_picker;
mod thumbs;
mod view;

#[cfg(test)]
mod tests;

/// The quiet window before a typed search applies.
pub const SEARCH_DEBOUNCE: Duration = Duration::from_millis(300);

/// One frame of slack on the search wake.
///
/// egui may run the wake frame slightly before the deadline, so each wake
/// frame asks for the remaining time plus one frame.
pub const WAKE_SLACK: Duration = Duration::from_millis(16);

/// The gallery panel: the top strip and the virtual grid.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent one-shot or switch; none combine into a state"
)]
pub struct Gallery {
    /// Every item in the gallery, in no fixed order.
    items: Vec<GridItem>,
    /// The active scope tab.
    scope: Scope,
    /// The folder that the folder scope shows, or none.
    folder: Option<PathBuf>,
    /// The folder path as the caller gave it, or none.
    ///
    /// A scanner reports items under the path it was given, so an item parent
    /// may match this path and not the canonical one.
    raw_folder: Option<PathBuf>,
    /// The text the user typed.
    search: String,
    /// The paths that the database filter keeps, or none for no filter.
    filter_result: Option<HashSet<PathBuf>>,
    /// The color, tag, and folder filters.
    bar: FilterBar,
    /// The tag names that the tag menu lists.
    tags: Vec<String>,
    /// The folder paths that the folder menu lists.
    folders: Vec<String>,
    /// Whether the color row shows.
    colors_enabled: bool,
    /// What the filter bar reported since the last take.
    filter_events: Shown,
    /// The "Manage tags" window.
    tag_manager: TagManager,
    /// The timer that applies the typed search.
    debouncer: Debouncer,
    /// The current sort order.
    sort_mode: SortMode,
    /// The selected cell indices.
    selection: Selection,
    /// Grows each time the result of `selected_paths` changes.
    selection_revision: u64,
    /// The selected paths that the revision last saw.
    seen_paths: Vec<PathBuf>,
    /// The display position that the next grid frame scrolls into view.
    scroll_to: Option<usize>,
    /// An offset in points that the next grid frame takes, or none.
    scroll_pin: Option<f32>,
    /// Where the scroll area stood after the last grid frame.
    scroll_info: ScrollInfo,
    /// Where the first removed tile stood, as a display position.
    removed_at: Option<usize>,
    /// Whether the sort mode changed since the last take.
    sort_changed: bool,
    /// Item indices in sort order.
    order: Vec<usize>,
    /// Item indices in display order, after the scope and name filters.
    visible: Vec<usize>,
    /// How many items the scope holds, before the filters.
    scoped: usize,
    /// Item index by path, so a thumbnail setter does not scan the list.
    index: HashMap<PathBuf, usize>,
    /// Item indices of the tiles the last frame painted.
    painted: Vec<usize>,
    /// Reused buffer for the tiles of the frame in progress.
    painted_scratch: Vec<usize>,
    /// Grows each time the painted set changes.
    visible_revision: u64,
    /// Whether a scan or a query is still running.
    loading: bool,
    /// Whether the empty card button was clicked since the last take.
    open_folder_requested: bool,
    /// Whether the search field should take focus at its next draw.
    search_focus_requested: bool,
    /// The image path that waits for the app to open it, or none.
    open_request: Option<PathBuf>,
    /// The file of the tile under a press that may become a drag, or none.
    pressed_tile: Option<PathBuf>,
    /// The files that wait for the app to drag them out, or none.
    drag_request: Option<DragRequest>,
    /// The folder that opens, which the header names early.
    opening: loading::Loading,
    /// The notice line at the foot of the gallery.
    notice: notice::Notice,
    /// The tile menu and the choices it made since the last take.
    tile_menu: context_menu::TileMenu,
    /// The Rename dialog, or none while it is closed.
    rename: Option<rename_dialog::RenameDialog>,
    /// The Delete dialog, or none while it is closed.
    delete: Option<delete_dialog::DeleteDialog>,
    /// The tag picker, or none while it is closed.
    tag_picker: Option<tag_picker::TagPicker>,
    /// The canvases the "Add to canvas" submenu offers: their files and names.
    canvas_choices: Vec<(PathBuf, String)>,
}

impl Gallery {
    /// Build an empty gallery with the given sort mode.
    #[must_use]
    pub fn new(sort_mode: SortMode) -> Self {
        Self {
            items: Vec::new(),
            scope: Scope::Folder,
            folder: None,
            raw_folder: None,
            search: String::new(),
            filter_result: None,
            bar: FilterBar::default(),
            tags: Vec::new(),
            folders: Vec::new(),
            colors_enabled: true,
            filter_events: Shown::default(),
            tag_manager: TagManager::default(),
            debouncer: Debouncer::default(),
            sort_mode,
            selection: Selection::default(),
            selection_revision: 0,
            seen_paths: Vec::new(),
            scroll_to: None,
            scroll_pin: None,
            scroll_info: ScrollInfo::default(),
            removed_at: None,
            sort_changed: false,
            order: Vec::new(),
            visible: Vec::new(),
            scoped: 0,
            index: HashMap::new(),
            painted: Vec::new(),
            painted_scratch: Vec::new(),
            visible_revision: 0,
            loading: false,
            open_folder_requested: false,
            search_focus_requested: false,
            open_request: None,
            pressed_tile: None,
            drag_request: None,
            opening: loading::Loading::default(),
            notice: notice::Notice::default(),
            tile_menu: context_menu::TileMenu::default(),
            rename: None,
            delete: None,
            tag_picker: None,
            canvas_choices: Vec::new(),
        }
    }

    /// Replace the canvases the "Add to canvas" submenu offers.
    pub fn set_canvas_choices(&mut self, choices: Vec<(PathBuf, String)>) {
        self.canvas_choices = choices;
    }

    /// Replace the items, cache their names, and sort them.
    ///
    /// The selection and its anchor stay by path. A selected path that is not
    /// in the new list drops out.
    pub fn set_items(&mut self, mut items: Vec<GridItem>) {
        for item in &mut items {
            item.refresh_name();
        }
        let path_at = |index: usize| self.items.get(index).map(|item| item.path.clone());
        let kept: Vec<PathBuf> = self.selection.iter().filter_map(path_at).collect();
        let anchor = self.selection.anchor().and_then(path_at);
        self.index.clear();
        for (position, item) in items.iter().enumerate() {
            // The first item wins when a path repeats.
            self.index.entry(item.path.clone()).or_insert(position);
        }
        self.items = items;
        self.selection = Selection::from_parts(
            kept.iter().filter_map(|path| self.index.get(path).copied()),
            anchor.and_then(|path| self.index.get(&path).copied()),
        );
        self.painted.clear();
        self.visible_revision += 1;
        self.resort();
    }

    /// Set the folder that the folder scope shows.
    ///
    /// The path is canonicalized once, here, so a `..` step or a symlink in the
    /// caller's path cannot empty the gallery. A path that does not exist keeps
    /// its text, because canonicalization needs a real file system entry.
    pub fn set_folder(&mut self, folder: Option<PathBuf>) {
        let shown = folder
            .as_ref()
            .map(|path| dunce::canonicalize(path).unwrap_or_else(|_| path.clone()));
        // A load of the same folder again sets it once more. The place that a
        // delete recorded must survive that, so only a real switch forgets it.
        if shown != self.folder {
            self.removed_at = None;
        }
        self.folder = shown;
        self.raw_folder = folder;
        self.refresh_view();
    }

    /// The folder that the folder scope shows.
    #[must_use]
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// The current sort mode.
    #[must_use]
    pub fn sort_mode(&self) -> SortMode {
        self.sort_mode
    }

    /// Set the sort mode, resort, and clear the changed flag.
    pub fn set_sort_mode(&mut self, mode: SortMode) {
        self.sort_mode = mode;
        self.resort();
        self.sort_changed = false;
    }

    /// Return the sort mode once after a sort change, and clear the flag.
    pub fn take_sort_changed(&mut self) -> Option<SortMode> {
        if !self.sort_changed {
            return None;
        }
        self.sort_changed = false;
        Some(self.sort_mode)
    }

    /// Return the filters and scope once after a bar change or a scope switch.
    pub fn take_filter_change(&mut self) -> Option<(FilterState, FilterScope)> {
        if !std::mem::take(&mut self.filter_events.changed) {
            return None;
        }
        Some((self.bar.state.clone(), self.filter_scope()))
    }

    /// Replace the tag names and folder paths that the filter menus list.
    ///
    /// Active tag and folder chips that the new lists lack are dropped, and
    /// that flags a filter change.
    pub fn set_filter_lists(&mut self, tags: Vec<String>, folders: Vec<String>) {
        self.tags = tags;
        self.folders = folders;
        let pruned_folders = self.bar.prune_folders(&self.folders);
        let pruned_tags = self.bar.prune_tags(&self.tags);
        self.filter_events.changed |= pruned_folders || pruned_tags;
    }

    /// Rename an active tag chip in place and flag a filter change.
    /// If `new` is active too, the old chip is dropped.
    ///
    /// Call it before `set_filter_lists`, so the new list does not read the
    /// rename as a removed tag. An inactive tag changes nothing.
    pub fn rename_filter_tag(&mut self, old: &str, new: &str) {
        self.filter_events.changed |= self.bar.rename_tag(old, new);
    }

    /// Flag a filter change so the caller runs the query again.
    pub fn refresh_filter(&mut self) {
        self.filter_events.changed = true;
    }

    /// The tag names and folder paths that the filter menus list.
    #[must_use]
    pub fn filter_lists(&self) -> (&[String], &[String]) {
        (&self.tags, &self.folders)
    }

    /// Keep only the items whose path is in `paths`, or all items for `None`.
    ///
    /// The set holds paths in the form of the item paths.
    pub fn set_filter_result(&mut self, paths: Option<HashSet<PathBuf>>) {
        self.filter_result = paths;
        self.refresh_view();
    }

    /// Return true once after a tag or folder menu opened, and clear the flag.
    pub fn take_filter_menu_opened(&mut self) -> bool {
        std::mem::take(&mut self.filter_events.opened)
    }

    /// Show or hide the color row. Hiding clears the color filters.
    pub fn set_colors_enabled(&mut self, enabled: bool) {
        self.colors_enabled = enabled;
        if enabled {
            return;
        }
        let before = (self.bar.state.colors.len(), self.bar.state.transparent);
        self.bar.clear_colors();
        self.filter_events.changed |= before != (0, false);
    }

    /// Whether the color row shows.
    #[must_use]
    pub fn colors_enabled(&self) -> bool {
        self.colors_enabled
    }

    /// Number of items the filters show.
    #[must_use]
    pub fn visible_len(&self) -> usize {
        self.visible.len()
    }

    /// Number of items the scope holds, before the filters.
    #[must_use]
    pub fn scoped_len(&self) -> usize {
        self.scoped
    }

    /// The text the search field edits.
    pub(crate) fn search_mut(&mut self) -> &mut String {
        &mut self.search
    }

    /// The cached item indices in display order, after the filters.
    #[cfg(test)]
    pub(crate) fn visible_order(&self) -> &[usize] {
        &self.visible
    }

    /// Draw the top strip and the grid.
    ///
    /// The header draws first and refreshes the cached view. The info row and
    /// the grid then paint that one set in this frame.
    pub fn show(&mut self, ui: &mut Ui) {
        self.show_at(ui, Instant::now());
    }

    /// Draw the top strip, the notice line, and the grid, with `now` as the
    /// time of the frame.
    fn show_at(&mut self, ui: &mut Ui, now: Instant) {
        self.apply_pending_search(now);
        self.strip(ui);
        self.request_search_wake(ui, now);
        self.tag_manager.show(ui.ctx());
        self.show_rename(ui.ctx());
        self.show_delete(ui.ctx());
        self.show_notice(ui, now);
        ui.add_space(tokens::SPACING_S);
        self.grid(ui);
        self.show_tag_picker(ui);
    }

    /// Ask for a repaint while the search window runs.
    ///
    /// egui clears a delayed repaint request on each pass, so an early wake
    /// frame must ask again for the time that is left.
    fn request_search_wake(&self, ui: &Ui, now: Instant) {
        if let Some(left) = self.debouncer.remaining(now) {
            ui.ctx().request_repaint_after(left + WAKE_SLACK);
        }
    }

    /// Arm the search timer at `now`.
    pub(crate) fn arm_search(&mut self, now: Instant) {
        self.debouncer.arm(now);
    }

    /// Apply a sort pill pick: resort, rebuild the view, and flag the change.
    fn pick_sort_mode(&mut self, mode: SortMode) {
        if mode == self.sort_mode {
            return;
        }
        self.sort_mode = mode;
        self.resort();
        self.sort_changed = true;
    }

    /// Sort the item indices into the current mode and rebuild the view.
    fn resort(&mut self) {
        self.order = items_in_order(&self.items, self.sort_mode);
        self.refresh_view();
    }

    /// Apply the typed search once the quiet window has passed.
    fn apply_pending_search(&mut self, now: Instant) {
        if !self.debouncer.is_ready(now) {
            return;
        }
        let applied = self.search.to_lowercase();
        if applied == self.bar.state.text {
            return;
        }
        self.bar.state.text = applied;
        self.refresh_view();
    }

    /// Draw the filtered items through the virtual grid.
    fn grid(&mut self, ui: &mut Ui) {
        if let Some(kind) = self.empty_kind() {
            self.scroll_to = None;
            self.painted_scratch.clear();
            self.record_painted();
            if kind != EmptyKind::EmptyFolder {
                self.close_tile_menu();
            }
            self.show_empty(ui, kind);
            self.show_tile_menu(ui);
            return;
        }
        let grid = VirtualGrid {
            metrics: metrics_for(ui.available_width()),
            item_count: self.visible.len(),
        };
        self.painted_scratch.clear();
        // A pinned offset wins over a reveal.
        let scroll = match (self.scroll_pin.take(), self.scroll_to.take()) {
            (Some(y), _) => Scroll::Pin(y),
            (None, Some(position)) => Scroll::Reveal(position),
            (None, None) => Scroll::Keep,
        };
        let response = grid.show_items_collect(
            ui,
            &self.items,
            &self.visible,
            &self.selection,
            &mut self.painted_scratch,
            scroll,
        );
        self.scroll_info = response.scroll;
        self.record_painted();
        self.follow_press(ui, response.press);
        if let Some(click) = response.click {
            self.apply_grid_click(click);
        }
        if let Some(click) = response.double_click {
            self.apply_grid_double_click(click);
        }
        if let Some(click) = response.secondary_click {
            self.open_tile_menu(ui, click);
        }
        if response.empty_secondary_click {
            self.open_empty_space_menu(ui);
        }
        self.show_tile_menu(ui);
    }
}
