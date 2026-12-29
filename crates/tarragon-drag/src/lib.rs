//! Drags files out of a window into other applications.
//!
//! winit 0.30 can receive dropped files but cannot start a drag. This crate
//! adds the missing half. It holds the `unsafe` code of the workspace, because
//! the window systems hand out raw pointers. The one exception is the app's
//! call of [`DragSource::new`].
//!
//! Wayland, X11, and Windows are supported. Elsewhere [`DragSource::new`]
//! returns [`DragError::Unsupported`].

mod image;
#[cfg(target_os = "linux")]
mod uri;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(windows)]
mod win32;
#[cfg(target_os = "linux")]
mod worker;
#[cfg(target_os = "linux")]
mod x11;

use std::path::PathBuf;
use std::sync::Arc;
#[cfg(any(target_os = "linux", windows))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "linux")]
use raw_window_handle::RawDisplayHandle;
#[cfg(any(target_os = "linux", windows))]
use raw_window_handle::RawWindowHandle;
use raw_window_handle::{HandleError, HasDisplayHandle, HasWindowHandle};
#[cfg(windows)]
use win32::Worker;
#[cfg(target_os = "linux")]
use worker::Worker;

pub use image::DragImage;

/// What the receiving application did with the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAction {
    /// It copied them, or only read them.
    Copy,
    /// It moved them. The receiver moves the files itself.
    Move,
    /// It made links to them.
    Link,
    /// It did not name an action.
    Unknown,
}

/// Names one drag of a [`DragSource`].
///
/// A receiver may still read the files of one drag while the next one runs, so
/// the events of two drags can mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragId(pub u64);

#[cfg(any(target_os = "linux", windows))]
type OnEvent = Box<dyn Fn(DragId, DragEvent) + Send>;

/// What happened to a drag.
///
/// On Wayland and Windows the window does not see the button release that ends
/// a drag. The first event of a drag tells that the button is up, or that
/// Escape has ended the drag before that. The exceptions are `Failed`, and on
/// Windows `Cancelled` because another drag still ran: the button may still be
/// down then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEvent {
    /// The user dropped the files on another application. It may take any time
    /// to read them, for example while it shows a menu. `Finished`,
    /// `Cancelled`, or `Failed` follows.
    Dropped,
    /// The other application is done with the files.
    Finished(DropAction),
    /// Nothing took the files, the user cancelled, or on Windows another drag
    /// still ran.
    Cancelled,
    /// The system refused the drag, or the connection failed before the drag
    /// was over. The log has the reason.
    Failed,
    /// The drag did not start, because the left button was not down.
    NotPressed,
}

/// Why a drag cannot start.
#[derive(Debug, thiserror::Error)]
pub enum DragError {
    /// This window system has no support.
    #[error("dragging files out is not supported on this window system")]
    Unsupported,
    /// The window gave no native handle.
    #[error("the window has no native handle: {0}")]
    Handle(#[from] HandleError),
    /// The connection to the window system could not be set up.
    #[error("cannot set up dragging: {0}")]
    Setup(String),
    /// There was no file to drag.
    #[error("there is no file to drag")]
    NoFiles,
    /// A path was not absolute, so other applications could not find it.
    #[error("{} is not an absolute path", .0.display())]
    RelativePath(PathBuf),
    /// The drag picture has an unusable size, scale, or byte count.
    #[error("the drag picture is not valid")]
    BadImage,
    /// The connection to the window system ended.
    #[error("the connection for dragging has closed")]
    Closed,
}

/// Starts file drags from one window.
pub struct DragSource {
    // The worker uses pointers that belong to the window, so it is declared,
    // and dropped, before the window.
    #[cfg(any(target_os = "linux", windows))]
    worker: Worker,
    #[cfg(any(target_os = "linux", windows))]
    next_id: AtomicU64,
    _window: Arc<dyn Send + Sync>,
}

impl DragSource {
    /// Connects to the window system of `window`.
    ///
    /// `on_event` runs for each event of a drag: on another thread on Linux,
    /// and on the thread of the window on Windows.
    ///
    /// On Windows, call this on the thread of the window. The `DragSource`
    /// stays on that thread.
    ///
    /// # Errors
    ///
    /// Returns an error when the window system is not supported or refuses
    /// the connection, or when a Windows window belongs to another thread.
    ///
    /// # Safety
    ///
    /// The `DragSource` must be dropped before the display connection of
    /// `window` closes. In winit the event loop owns that connection, and the
    /// window does not keep it open. An eframe app can drop the `DragSource` in
    /// `App::on_exit`. Leaking it is not allowed either, because its thread
    /// goes on using the connection.
    ///
    /// The native display and surface of `window` must stay the same and stay
    /// valid for as long as `window` lives. This is true for a winit window.
    #[expect(unsafe_code, reason = "the types cannot tie it to the event loop")]
    pub unsafe fn new<W>(
        window: Arc<W>,
        on_event: impl Fn(DragId, DragEvent) + Send + 'static,
    ) -> Result<Self, DragError>
    where
        W: HasDisplayHandle + HasWindowHandle + Send + Sync + 'static,
    {
        #[cfg(target_os = "linux")]
        {
            let display = window.display_handle()?.as_raw();
            let native = window.window_handle()?.as_raw();
            let on_event: OnEvent = Box::new(on_event);
            let worker = match (display, native) {
                (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) => {
                    // SAFETY: `Self` holds the window until the worker is
                    // dropped, and the caller drops `Self` before the
                    // connection closes.
                    unsafe { wayland::guest(display, surface, on_event) }
                }
                (_, RawWindowHandle::Xlib(handle)) => {
                    x11::guest(u32::try_from(handle.window).map_err(setup)?, on_event)
                }
                (_, RawWindowHandle::Xcb(handle)) => x11::guest(handle.window.get(), on_event),
                _ => Err(DragError::Unsupported),
            }?;
            Ok(Self {
                worker,
                next_id: AtomicU64::new(0),
                _window: window,
            })
        }
        #[cfg(windows)]
        {
            let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
                return Err(DragError::Unsupported);
            };
            Ok(Self {
                worker: win32::guest(handle.hwnd.get(), Box::new(on_event))?,
                next_id: AtomicU64::new(0),
                _window: window,
            })
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            drop((window, on_event));
            Err(DragError::Unsupported)
        }
    }

    /// Starts to drag `paths`. Call it while the left button is down.
    /// `image` follows the pointer.
    ///
    /// The call returns at once. The events of the drag arrive through
    /// `on_event`, with the returned id.
    ///
    /// Windows may give the other application the short form of a long path,
    /// such as `C:\PICTUR~1\cat.png`.
    ///
    /// # Errors
    ///
    /// Returns an error when `paths` is empty or holds a relative path, or
    /// when the connection has closed. On Windows a missing file is an error
    /// too.
    pub fn start(&self, paths: &[PathBuf], image: Option<DragImage>) -> Result<DragId, DragError> {
        check_paths(paths)?;
        #[cfg(any(target_os = "linux", windows))]
        {
            let id = DragId(self.next_id.fetch_add(1, Ordering::Relaxed));
            #[cfg(target_os = "linux")]
            self.worker.start(id, uri::uri_list(paths), image)?;
            #[cfg(windows)]
            self.worker.start(id, paths, image)?;
            Ok(id)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            drop(image);
            Err(DragError::Unsupported)
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
fn setup(error: impl std::fmt::Display) -> DragError {
    DragError::Setup(error.to_string())
}

fn check_paths(paths: &[PathBuf]) -> Result<(), DragError> {
    if paths.is_empty() {
        return Err(DragError::NoFiles);
    }
    match paths.iter().find(|path| !path.is_absolute()) {
        Some(path) => Err(DragError::RelativePath(path.clone())),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_without_files_is_refused() {
        assert!(matches!(check_paths(&[]), Err(DragError::NoFiles)));
    }

    #[test]
    fn a_relative_path_among_absolute_ones_is_refused() {
        let paths = [std::env::temp_dir(), PathBuf::from("cat.png")];
        let Err(DragError::RelativePath(path)) = check_paths(&paths) else {
            panic!("the relative path was accepted");
        };
        assert_eq!(path, PathBuf::from("cat.png"));
    }

    #[test]
    fn absolute_paths_are_accepted() {
        assert!(check_paths(&[std::env::temp_dir()]).is_ok());
    }
}
