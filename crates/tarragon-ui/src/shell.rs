//! Application shell: the window frame, the top bar, and the dock panels.
//!
//! The four panels sit in a dock, so the user can resize and move them.

use egui::{CentralPanel, Frame, Margin, Panel, Ui};
use egui_dock::{DockArea, DockState, Style};
use tarragon_core::sorting::SortMode;

use crate::canvas::{CanvasEvent, CanvasView};
use crate::crash_card::{CrashCard, CrashCardEvent, CrashReport};
use crate::gallery::Gallery;
use crate::grid::GridItem;
use crate::layout::{
    Pane, first_dock, from_json, is_visible, keep_gallery_wide, set_visible, to_json,
};
use crate::prefs::Prefs;
use crate::preview::{Preview, PreviewEvent};
use crate::sidebar::panel::{Sidebar, SidebarEvent};
use crate::status::{self, Job};
use crate::theme::{dock_title_style, panel_frame};
use crate::tokens;
use crate::update_bar::{UpdateBar, UpdateEvent, UpdateNotice};

mod dock;
mod keys;
mod log_panel;
mod menu;
mod prefs;
mod top_bar;
pub use log_panel::{LogLevel, LogLine, LogPanelEvents, LogSlice, LogSource, LogView};
pub use prefs::{CanvasExportScale, MenuEvent};

/// The product name shown in the wordmark.
pub const PRODUCT_NAME: &str = "Tarragon";

/// The Library dock name: the menu label, the panel id, and the panel title.
pub const DOCK_LIBRARY: &str = "Library";
/// The Gallery dock name: the menu label.
pub const DOCK_GALLERY: &str = "Gallery";
/// The Preview dock name: the menu label, the panel id, and the panel title.
pub const DOCK_PREVIEW: &str = "Preview";
/// The Log dock name: the menu label, the panel id, and the panel title.
pub const DOCK_LOG: &str = "Log";

/// The workspace the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Workspace {
    /// The docked Gallery layout.
    #[default]
    Gallery,
    /// The Canvases view: the canvas list and the board.
    Canvases,
}

impl Workspace {
    /// The switch label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Gallery => "Gallery",
            Self::Canvases => "Canvases",
        }
    }
}

/// The window frame. The dock holds which panels show and where they sit.
pub struct Shell {
    /// The gallery strip and grid in the centre panel.
    gallery: Gallery,
    /// The Library panel in the left dock.
    sidebar: Sidebar,
    /// The Preview panel in the right dock.
    preview: Preview,
    /// The gallery selection revision that the Preview last saw.
    seen_selection: u64,
    /// Where each panel sits and how big it is. A hidden panel is not in it.
    dock: DockState<Pane>,
    /// The window over the dock that reports an earlier crash.
    crash_card: CrashCard,
    /// The bar that tells about a new version.
    update_bar: UpdateBar,
    /// The Preferences window over the dock.
    prefs: Prefs,
    /// The jobs the status bar shows, in start order.
    jobs: Vec<Job>,
    /// The menu choices that the app has not taken yet.
    menu_events: Vec<MenuEvent>,
    /// What earlier frames showed of Ctrl and V. Paste reads a V release that
    /// has no press, so it needs this history.
    prev_keys: keys::PrevKeys,
    /// Which workspace the window shows.
    workspace: Workspace,
    /// The canvas list and the board.
    canvas: CanvasView,
}

impl Shell {
    /// Build the frame with the mockup defaults: the three panels shown and
    /// the log hidden.
    #[must_use]
    pub fn new() -> Self {
        Self {
            gallery: Gallery::new(SortMode::Natural),
            sidebar: Sidebar::default(),
            preview: Preview::default(),
            seen_selection: 0,
            dock: first_dock(),
            crash_card: CrashCard::default(),
            update_bar: UpdateBar::default(),
            prefs: Prefs::default(),
            jobs: Vec::new(),
            menu_events: Vec::new(),
            prev_keys: keys::PrevKeys::default(),
            workspace: Workspace::Gallery,
            canvas: CanvasView::new(),
        }
    }

    /// The workspace the window shows.
    #[must_use]
    pub fn workspace(&self) -> Workspace {
        self.workspace
    }

    /// Show `workspace`. The dock keeps its layout while the Canvases view
    /// shows, so switching back finds the same panels and sizes.
    pub fn set_workspace(&mut self, workspace: Workspace) {
        if workspace == Workspace::Canvases {
            self.gallery.drop_search_focus_request();
        }
        self.workspace = workspace;
    }

    /// The Canvas workspace, to read the zoom and the save mark.
    #[must_use]
    pub fn canvas(&self) -> &CanvasView {
        &self.canvas
    }

    /// The Canvas workspace, for the app to set the list and the save mark.
    pub fn canvas_mut(&mut self) -> &mut CanvasView {
        &mut self.canvas
    }

    /// Return the canvas choices since the last call, and clear them.
    pub fn take_canvas_events(&mut self) -> Vec<CanvasEvent> {
        self.canvas.take_events()
    }

    /// Set the jobs the status bar shows, in start order. An empty list shows
    /// none.
    pub fn set_jobs(&mut self, jobs: Vec<Job>) {
        self.jobs = jobs;
    }

    /// Show the crash card for `report` over the dock from the next frame.
    pub fn show_crash_report(&mut self, report: CrashReport) {
        self.crash_card.show_report(report);
    }

    /// Return the crash card choices since the last call, and clear them.
    pub fn take_crash_events(&mut self) -> Vec<CrashCardEvent> {
        self.crash_card.take_events()
    }

    /// Show `notice` in the update bar, or hide the bar.
    pub fn set_update_notice(&mut self, notice: Option<UpdateNotice>) {
        self.update_bar.set(notice);
    }

    /// What the update bar tells, or none while it is hidden.
    #[must_use]
    pub fn update_notice(&self) -> Option<&UpdateNotice> {
        self.update_bar.notice()
    }

    /// Return the update bar choices since the last call, and clear them.
    pub fn take_update_events(&mut self) -> Vec<UpdateEvent> {
        self.update_bar.take_events()
    }

    /// Whether the Library dock is visible.
    #[must_use]
    pub fn library_visible(&self) -> bool {
        is_visible(&self.dock, Pane::Library)
    }

    /// Whether the Gallery panel is visible.
    #[must_use]
    pub fn gallery_visible(&self) -> bool {
        is_visible(&self.dock, Pane::Gallery)
    }

    /// Whether the Preview dock is visible.
    #[must_use]
    pub fn preview_visible(&self) -> bool {
        is_visible(&self.dock, Pane::Preview)
    }

    /// Whether the Log panel is visible.
    #[must_use]
    pub fn log_visible(&self) -> bool {
        is_visible(&self.dock, Pane::Log)
    }

    /// Replace the items that the gallery shows.
    pub fn set_items(&mut self, items: Vec<GridItem>) {
        self.gallery.set_items(items);
    }

    /// Set the open folder: the gallery folder scope and the Library highlight.
    ///
    /// The folder tab draws this folder once a scan supplies one.
    pub fn set_folder(&mut self, folder: Option<std::path::PathBuf>) {
        self.sidebar.set_open_folder(folder.clone());
        self.gallery.set_folder(folder);
    }

    /// The Library panel, for the app to set the roots and the favorites.
    pub fn sidebar_mut(&mut self) -> &mut Sidebar {
        &mut self.sidebar
    }

    /// Return the Library events since the last call, and clear them.
    pub fn take_sidebar_events(&mut self) -> Vec<SidebarEvent> {
        self.sidebar.take_events()
    }

    /// The Preview panel, for the app to set the picture, colors, and tags.
    pub fn preview_mut(&mut self) -> &mut Preview {
        &mut self.preview
    }

    /// Return the Preview events since the last call, and clear them.
    pub fn take_preview_events(&mut self) -> Vec<PreviewEvent> {
        self.preview.take_events()
    }

    /// The paths of the selected gallery items, in display order.
    #[must_use]
    pub fn selected_paths(&self) -> Vec<std::path::PathBuf> {
        self.gallery.selected_paths()
    }

    /// The size of the selected gallery items together, in bytes.
    #[must_use]
    pub fn selected_bytes(&self) -> u64 {
        self.gallery.selected_bytes()
    }

    /// The selected path when exactly one gallery item is selected.
    #[must_use]
    pub fn sole_selected(&self) -> Option<&std::path::Path> {
        self.gallery.sole_selected()
    }

    /// A counter that grows each time `selected_paths` returns another list.
    #[must_use]
    pub fn selection_revision(&self) -> u64 {
        self.gallery.selection_revision()
    }

    /// The gallery, for the app to read what it shows.
    #[must_use]
    pub fn gallery(&self) -> &Gallery {
        &self.gallery
    }

    /// The gallery, for the app to set tile textures and read the visible tiles.
    pub fn gallery_mut(&mut self) -> &mut Gallery {
        &mut self.gallery
    }

    /// Set the gallery sort mode and return the frame.
    #[must_use]
    pub fn with_sort_mode(mut self, mode: SortMode) -> Self {
        self.gallery.set_sort_mode(mode);
        self
    }

    /// Return the sort mode once after a sort change, and clear the flag.
    pub fn take_sort_changed(&mut self) -> Option<SortMode> {
        self.gallery.take_sort_changed()
    }

    /// Return the image path to open once after a double-click or Enter, and
    /// clear the request.
    pub fn take_open_request(&mut self) -> Option<std::path::PathBuf> {
        self.gallery.take_open_request()
    }

    /// Return the files once after the user began to drag tiles, and clear the
    /// request.
    pub fn take_drag_request(&mut self) -> Option<crate::gallery::DragRequest> {
        self.gallery.take_drag_request()
    }

    /// Show or hide the Log panel. Returns the new state.
    pub fn toggle_log(&mut self) -> bool {
        self.toggle(Pane::Log)
    }

    /// Flip one panel and return its new state.
    fn toggle(&mut self, pane: Pane) -> bool {
        let show = !is_visible(&self.dock, pane);
        set_visible(&mut self.dock, pane, show);
        show
    }

    /// Restore the mockup defaults for the dock sizes and panel visibility.
    /// The Log starts hidden, as on a fresh start.
    ///
    /// The gallery items and the sort mode stay as they are.
    pub fn reset_layout(&mut self) {
        self.dock = first_dock();
    }

    /// The dock as JSON text, for saving between runs.
    #[must_use]
    pub fn layout_json(&self) -> String {
        to_json(&self.dock)
    }

    /// Replace the dock with a saved layout. Returns false, and keeps the
    /// current dock, when the text is not a valid layout. The caller uses
    /// the result to choose the default for the Log panel.
    pub fn restore_layout(&mut self, text: &str) -> bool {
        let Some(dock) = from_json(text) else {
            return false;
        };
        self.dock = dock;
        true
    }

    /// Draw one frame of the shell with an empty log.
    pub fn show(&mut self, ui: &mut Ui) {
        self.show_with_log(
            ui,
            &LogView {
                source: &LogSlice(&[]),
                debug: false,
            },
        );
    }

    /// Draw one frame of the shell, and show `log` in the Log panel.
    ///
    /// The panel reads `log` only while it is visible, so a caller can skip
    /// building the lines when `log_visible()` is false.
    pub fn show_with_log(&mut self, ui: &mut Ui, log: &LogView<'_>) -> LogPanelEvents {
        let mut events = LogPanelEvents::default();
        let mut menu = None;
        let ctx = ui.ctx().clone();
        if self.workspace == Workspace::Gallery {
            self.handle_shortcuts(&ctx);
        }

        // A menu opened for the old selection would act on the wrong images.
        let revision = self.gallery.selection_revision();
        if revision != self.seen_selection {
            self.seen_selection = revision;
            self.preview.selection_changed();
        }

        Panel::top("tarragon-topbar")
            .exact_size(top_bar::TOP_BAR_HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(panel_frame(
                tokens::BG_SECONDARY,
                Margin::symmetric(top_bar::BAR_PAD_X, 0),
            ))
            .show(ui, |ui| self.top_bar(ui, &ctx));
        self.update_bar.show(ui);

        Panel::bottom("tarragon-status")
            .exact_size(status::STATUS_HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(panel_frame(
                tokens::BG_SECONDARY,
                Margin::symmetric(status::STATUS_PAD_X, 0),
            ))
            .show(ui, |ui| {
                status::show(ui, &self.jobs, self.gallery.selected_count());
            });

        // The dock fills what the bars leave. It owns the panel sizes and
        // places. The Canvases view takes the same room and leaves the dock
        // alone, so switching back finds the same layout.
        CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
            if self.workspace == Workspace::Canvases {
                let blocked = self.crash_card.is_open()
                    || self.prefs.is_open()
                    || self.gallery.manager_open()
                    || self.gallery.rename_open()
                    || self.gallery.delete_open()
                    || self.gallery.tag_picker_open();
                self.canvas.set_keys_blocked(blocked);
                self.canvas.show(ui);
                return;
            }
            let mut style = Style::from_egui(ui.style());
            // The strip height follows the caption token, not the body line
            // height.
            dock_title_style(&mut style, tokens::SIZE_CAPTION);
            let separator = style.separator.width;
            let mut panes = dock::Panes {
                sidebar: &mut self.sidebar,
                gallery: &mut self.gallery,
                preview: &mut self.preview,
                log,
                events: &mut events,
                menu: &mut menu,
            };
            let before = tab_places(&self.dock);
            // The tab bar is the panel title: no buttons, only the right-click menu.
            DockArea::new(&mut self.dock)
                .style(style)
                .show_close_buttons(false)
                .show_add_buttons(false)
                .show_add_popup(false)
                .show_leaf_close_all_buttons(false)
                .show_leaf_collapse_buttons(false)
                .show_inside(ui, &mut panes);
            // A drop or the menu changes the tree after the panels are laid out,
            // so the new places need one more frame. Comparing the few tab
            // places is cheaper than tracking the drag state.
            if let Some(action) = menu {
                self.apply_tab_menu(action);
                ui.ctx().request_repaint();
            } else if tab_places(&self.dock) != before {
                ui.ctx().request_repaint();
            }
            // The clamp moves a fraction after the draw, so the panels show the
            // new width one frame later. The next call finds nothing short and
            // returns false, so the repaints stop.
            if keep_gallery_wide(&mut self.dock, tokens::GALLERY_MIN_WIDTH, separator) {
                ui.ctx().request_repaint();
            }
        });
        // The card button opens the same picker as File > Open Folder.
        if self.gallery.take_open_folder_request() {
            self.menu_events.push(MenuEvent::OpenFolder);
            ctx.request_repaint();
        }
        self.crash_card.show(&ctx);
        self.prefs.show(&ctx);
        events
    }
}

/// Where each panel sits in the dock: its surface, node, and tab slot.
fn tab_places(dock: &DockState<Pane>) -> Vec<(egui_dock::TabPath, Pane)> {
    dock.iter_all_tabs()
        .map(|(path, pane)| (path, *pane))
        .collect()
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
