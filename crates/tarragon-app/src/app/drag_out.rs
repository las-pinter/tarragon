//! Dragging the files of the gallery out into other applications.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::Receiver;
use eframe::egui::{Context, Event, PointerButton, RawInput};
use tarragon_drag::{DragError, DragEvent, DragId, DragImage, DragSource};

use super::App;

mod picture;

/// Starts drags. A test has its own.
trait Start {
    /// Start to drag `paths`, as [`DragSource::start`] does.
    fn start(&self, paths: &[PathBuf], image: Option<DragImage>) -> Result<DragId, DragError>;
}

impl Start for DragSource {
    fn start(&self, paths: &[PathBuf], image: Option<DragImage>) -> Result<DragId, DragError> {
        DragSource::start(self, paths, image)
    }
}

/// The link to the window system.
struct Link {
    source: Box<dyn Start>,
    events: Receiver<(DragId, DragEvent)>,
}

/// What the events of one frame say.
#[derive(Default)]
struct News {
    /// The drag that held the pointer let go of it.
    let_go: bool,
    /// The window system refused or broke off a drag.
    failed: bool,
}

/// The drags out of the window.
pub(super) struct DragOut {
    /// The link, or why there is none.
    link: Result<Link, String>,
    /// The drag that holds the pointer.
    holding: Option<DragId>,
}

impl Default for DragOut {
    fn default() -> Self {
        Self {
            link: Err("there is no window".to_owned()),
            holding: None,
        }
    }
}

impl DragOut {
    /// Connect to the window system of the new window.
    #[expect(unsafe_code, reason = "the drag source needs a promise about its end")]
    fn connect(cc: &eframe::CreationContext<'_>) -> Self {
        let Some(window) = cc.winit_window() else {
            return Self::default();
        };
        let (sender, events) = crossbeam_channel::unbounded();
        let ctx = cc.egui_ctx.clone();
        let on_event = move |id, event| {
            tracing::debug!("{id:?}: {event:?}");
            // The receiver is gone only while the window closes.
            let _ = sender.send((id, event));
            ctx.request_repaint();
        };
        // SAFETY: only the app holds the source. The app drops it in `on_exit`,
        // or together with itself, and eframe drops the app before the event
        // loop.
        let source = unsafe { DragSource::new(Arc::clone(window), on_event) };
        let link = source
            .map(|source| Link {
                source: Box::new(source),
                events,
            })
            .map_err(|error| {
                tracing::warn!("cannot drag files out: {error}");
                error.to_string()
            });
        Self {
            link,
            holding: None,
        }
    }

    /// Start to drag `paths`, or say why not.
    fn start(&mut self, paths: &[PathBuf], image: Option<DragImage>) -> Result<(), String> {
        let link = self.link.as_ref().map_err(Clone::clone)?;
        let id = link
            .source
            .start(paths, image)
            .map_err(|error| error.to_string())?;
        self.holding = Some(id);
        Ok(())
    }

    /// Take the events that arrived. The first event of a drag tells that it let
    /// go of the pointer, so its later events, and those of older drags, do not
    /// count for that.
    fn news(&mut self) -> News {
        let mut news = News::default();
        let Ok(link) = &self.link else {
            return news;
        };
        for (id, event) in link.events.try_iter() {
            news.let_go |= self.holding.take_if(|holding| *holding == id).is_some();
            news.failed |= event == DragEvent::Failed;
        }
        news
    }
}

impl App {
    /// Get ready to drag files out of the window that `cc` describes.
    pub fn connect_drags(&mut self, cc: &eframe::CreationContext<'_>) {
        self.drag_out = DragOut::connect(cc);
    }

    /// Stop dragging. The window and its display connection close next.
    pub(super) fn stop_drags(&mut self) {
        self.drag_out = DragOut::default();
    }

    /// Say when a drag failed, and release the button in egui once a drag has
    /// let go of the pointer.
    ///
    /// The window system holds the pointer during a drag, so on some systems
    /// the window never sees the release.
    pub(super) fn follow_drags(&mut self, ctx: &Context, input: &mut RawInput) {
        let news = self.drag_out.news();
        if news.failed {
            let text = "Cannot drag the files: the window system ended the drag";
            self.notify(ctx, text.to_owned());
        }
        if !news.let_go {
            return;
        }
        let (pointer, modifiers) = ctx.input(|input| (input.pointer.clone(), input.modifiers));
        if !pointer.primary_down() {
            return;
        }
        // The release goes first: what else arrived belongs to a pointer that
        // is free again.
        let latest = pointer.latest_pos();
        let release = Event::PointerButton {
            pos: latest.or(pointer.press_origin()).unwrap_or_default(),
            button: PointerButton::Primary,
            pressed: false,
            modifiers,
        };
        let gone = latest.is_none().then_some(Event::PointerGone);
        input
            .events
            .splice(0..0, std::iter::once(release).chain(gone));
    }

    /// Start the drag that the user began on a tile, if there is one.
    pub(super) fn apply_drag_request(&mut self, ctx: &Context) {
        let Some(request) = self.shell.take_drag_request() else {
            return;
        };
        let asked = request.paths.len();
        let paths: Vec<PathBuf> = request
            .paths
            .into_iter()
            .filter(|path| !is_missing(path))
            .collect();
        if paths.len() < asked {
            tracing::warn!("{} dragged files are missing", asked - paths.len());
        }
        if paths.is_empty() {
            let text = if asked == 1 {
                "Cannot drag the file: it is missing"
            } else {
                "Cannot drag the files: they are missing"
            };
            self.notify(ctx, text.to_owned());
            return;
        }
        let tier = self.thumbnail_file(&request.tile);
        // A drag without a picture is still a drag.
        let image = picture::picture(ctx, tier.as_deref(), paths.len())
            .inspect_err(|error| tracing::warn!("cannot draw the drag picture: {error}"))
            .ok();
        if let Err(error) = self.drag_out.start(&paths, image) {
            tracing::warn!("cannot start a drag: {error}");
            self.notify(ctx, format!("Cannot drag the files: {error}"));
        }
    }

    /// The cached thumbnail file of `path`, if there is one.
    fn thumbnail_file(&self, path: &Path) -> Option<PathBuf> {
        let key = tarragon_core::path_key::path_key(path);
        let row = self
            .db
            .thumbnail(&key)
            .inspect_err(|error| {
                tracing::warn!("cannot read the row of {}: {error}", path.display());
            })
            .ok()??;
        row.thumbnail_cache_path
            .map(PathBuf::from)
            .filter(|tier| tier.is_file())
    }
}

/// Whether `path` is surely gone. A file that cannot be checked is not.
fn is_missing(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false))
}

#[cfg(test)]
mod tests;
