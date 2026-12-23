//! The single-instance guard.
//!
//! The first start takes an OS file lock and listens for one-line requests.
//! A later start finds the lock held, sends "open" with its folder
//! argument or "activate" without one, and exits. The OS drops the lock
//! when its process dies, so a crashed primary never blocks the next start.
//! The guard is best effort: any problem with it means the app starts
//! without one.

mod dir;
mod paths;
mod proto;
#[cfg(any(not(unix), test))]
mod tcp;
mod transport;
#[cfg(unix)]
mod unix;

#[cfg(test)]
mod tests;

use std::fs::{File, OpenOptions, TryLockError};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use paths::{Layout, Location};
use transport::{Forwarded, Transport, WakeFn};

#[cfg(not(unix))]
type Platform = tcp::TcpTransport;
#[cfg(unix)]
type Platform = unix::UnixTransport;

/// A function the listener calls after it sets the activate flag.
type Waker = Arc<dyn Fn() + Send + Sync>;

/// What a start found.
pub enum Outcome {
    /// This process is the first one. Keep the guard until the end.
    Primary(Guard),
    /// Another instance runs. It was asked to open the folder or to show its
    /// window, and it answered.
    Forwarded,
    /// Another instance holds the lock but did not answer in time. The text
    /// says why the last try failed.
    Unanswered(String),
    /// The guard could not be set up. The app runs without one.
    Unguarded(String),
}

/// The state shared with the listener thread.
#[derive(Clone, Default)]
struct Delivery {
    /// Set when a second start asked for the window.
    flag: Arc<AtomicBool>,
    /// The folder of the last open request not yet taken.
    folder: Arc<Mutex<Option<PathBuf>>>,
    /// Called after the flag is set.
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Delivery {
    /// Record a request, with the folder to open if any, and wake the UI.
    /// A later folder replaces one not yet taken.
    fn signal(&self, folder: Option<PathBuf>) {
        if folder.is_some() {
            *self.folder.lock().unwrap_or_else(PoisonError::into_inner) = folder;
        }
        self.flag.store(true, Ordering::Release);
        // Clone it out so no lock is held while it runs: it may call
        // `set_waker`. A panic in it must not end the listener thread.
        let waker = self
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = waker
            && std::panic::catch_unwind(AssertUnwindSafe(|| wake())).is_err()
        {
            tracing::error!("the activate waker panicked");
        }
    }
}

/// Proof that this process is the primary instance. Dropping it stops the
/// listener and removes the socket. The lock file stays, because deleting
/// it would open a race between two starts.
pub struct Guard {
    /// Where requests are recorded.
    delivery: Delivery,
    /// Tells the listener to end.
    stop: Arc<AtomicBool>,
    /// Ends the blocked accept of the listener.
    wake: WakeFn,
    /// The listener thread.
    thread: Option<JoinHandle<()>>,
    /// The files to remove on drop.
    files: Vec<PathBuf>,
    /// The held lock. It is released when the guard is gone.
    _lock: File,
}

impl Guard {
    /// Whether a second start asked for the window since the last call.
    ///
    /// Poll this each frame and raise the window. On Wayland a focus request
    /// has no effect, so also request user attention.
    pub fn take_activate_request(&self) -> bool {
        self.delivery.flag.swap(false, Ordering::AcqRel)
    }

    /// The folder a second start asked to open since the last call. Every
    /// open request also sets the activate request.
    pub fn take_open_request(&self) -> Option<PathBuf> {
        self.delivery
            .folder
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Set the function the listener calls after it records a request, for
    /// example one that asks the UI for a repaint. It runs on the listener
    /// thread. A later call replaces the earlier function.
    ///
    /// The function must not own the guard. If the last guard dropped on the
    /// listener thread, that thread would join itself.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *self
            .delivery
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(waker));
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Join only when the wake-up connect worked, so a failure cannot
        // hang the exit. A request is read within a fixed deadline, so the
        // listener is never busy for long.
        if (self.wake)()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
        // The files go before the lock is released, so a new primary never
        // loses its own socket to this cleanup.
        for file in &self.files {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Take the guard for the instance that owns `db_path`. When another
/// instance holds it, ask that one to open `folder`, or to show its window
/// when there is none.
///
/// Two starts share an instance when their database files share a folder.
pub fn acquire(db_path: &Path, folder: Option<&Path>) -> Outcome {
    acquire_in(
        db_path,
        folder,
        std::env::var_os("XDG_RUNTIME_DIR"),
        &std::env::temp_dir(),
        current_owner,
    )
}

/// The lock of an instance, held without a listener. While it lives, no start
/// for the same data can become the primary.
#[cfg(target_os = "linux")]
pub struct Hold {
    /// The held lock. It is released when the hold is gone.
    _lock: File,
}

/// Why the lock of an instance could not be held.
#[cfg(target_os = "linux")]
#[derive(Debug, thiserror::Error)]
pub enum HoldError {
    /// An instance runs on this data.
    #[error("Tarragon is running")]
    Running,
    /// The lock cannot be used, so nobody knows whether an instance runs.
    #[error("cannot tell whether Tarragon is running: {0}")]
    Unknown(String),
}

/// Keep the instance that owns `db_path` from starting. Unlike [`acquire`],
/// this never asks a running instance to show its window.
///
/// # Errors
///
/// Returns [`HoldError`] when an instance runs or the lock cannot be used.
#[cfg(target_os = "linux")]
pub fn hold(db_path: &Path) -> Result<Hold, HoldError> {
    hold_in(
        db_path,
        std::env::var_os("XDG_RUNTIME_DIR"),
        &std::env::temp_dir(),
        current_owner,
    )
}

/// [`hold`] with a private folder under `root`, for tests that must not touch
/// the runtime folder.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn hold_under(db_path: &Path, root: &Path) -> Result<Hold, HoldError> {
    hold_in(db_path, None, root, current_owner)
}

/// [`hold`] with the environment values passed in.
#[cfg(target_os = "linux")]
fn hold_in(
    db_path: &Path,
    xdg_runtime_dir: Option<std::ffi::OsString>,
    temp: &Path,
    owner: impl FnOnce(&Path) -> Owner,
) -> Result<Hold, HoldError> {
    let (location, uid) = find_location(xdg_runtime_dir, temp, owner);
    let layout = Layout::new(&location, &paths::key(&data_root(db_path)));
    let unknown = |error: std::io::Error| HoldError::Unknown(error.to_string());
    dir::prepare(&location, uid).map_err(unknown)?;
    let lock = open_lock(&layout.lock).map_err(unknown)?;
    match lock.try_lock() {
        Ok(()) => Ok(Hold { _lock: lock }),
        Err(TryLockError::WouldBlock) => Err(HoldError::Running),
        Err(TryLockError::Error(error)) => Err(unknown(error)),
    }
}

/// Who runs this process. It names the private folder and is checked as the
/// folder owner.
struct Owner {
    /// Keeps users apart in the temp folder.
    name: Option<std::ffi::OsString>,
    /// The user id, where the folder owner is checked.
    uid: Option<u32>,
}

/// Find the owner. On unix the id is the owner of a file we create, which the
/// environment cannot fake. The probe runs once per start.
#[cfg(unix)]
fn current_owner(temp: &Path) -> Owner {
    let uid = dir::own_uid(temp).ok();
    Owner {
        name: uid.map(|uid| uid.to_string().into()),
        uid,
    }
}

/// Find the owner by the user name.
#[cfg(not(unix))]
fn current_owner(_temp: &Path) -> Owner {
    Owner {
        name: std::env::var_os("USERNAME"),
        uid: None,
    }
}

/// [`acquire`] with the environment values passed in. `owner` runs only when
/// the temp folder is used.
fn acquire_in(
    db_path: &Path,
    folder: Option<&Path>,
    xdg_runtime_dir: Option<std::ffi::OsString>,
    temp: &Path,
    owner: impl FnOnce(&Path) -> Owner,
) -> Outcome {
    let (location, uid) = find_location(xdg_runtime_dir, temp, owner);
    let layout = Layout::new(&location, &paths::key(&data_root(db_path)));
    if cfg!(unix) && !layout.socket_path_fits() {
        return Outcome::Unguarded(format!(
            "the socket path is too long: {}",
            layout.sock.display()
        ));
    }
    prepare_and_acquire::<Platform>(&location, uid, &layout, folder)
}

/// The folder for the instance files, and the user id to check it against.
fn find_location(
    xdg_runtime_dir: Option<std::ffi::OsString>,
    temp: &Path,
    owner: impl FnOnce(&Path) -> Owner,
) -> (Location, Option<u32>) {
    let mut found = None;
    let location = paths::locate(xdg_runtime_dir, temp, || {
        let owner = owner(temp);
        let name = owner.name.clone();
        found = Some(owner);
        name
    });
    (location, found.and_then(|owner| owner.uid))
}

/// [`acquire`] with a private folder under `root`, for tests that must not
/// touch the runtime folder.
#[cfg(test)]
pub(crate) fn acquire_under(db_path: &Path, folder: Option<&Path>, root: &Path) -> Outcome {
    acquire_in(db_path, folder, None, root, current_owner)
}

/// The folder of the database file, as a canonical path when possible.
fn data_root(db_path: &Path) -> PathBuf {
    let parent = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    dunce::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf())
}

/// Check the folder, then take the guard.
fn prepare_and_acquire<T: Transport>(
    location: &Location,
    uid: Option<u32>,
    layout: &Layout,
    folder: Option<&Path>,
) -> Outcome {
    if let Err(error) = dir::prepare(location, uid) {
        return Outcome::Unguarded(format!("cannot use {}: {error}", location.dir().display()));
    }
    acquire_with::<T>(layout, folder)
}

/// Open the lock file, creating it when it is missing.
fn open_lock(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Take the lock. The holder becomes the primary. Any other process sends
/// its request to the primary.
fn acquire_with<T: Transport>(layout: &Layout, folder: Option<&Path>) -> Outcome {
    let lock = match open_lock(&layout.lock) {
        Ok(lock) => lock,
        Err(error) => {
            return Outcome::Unguarded(format!(
                "cannot open the lock file {}: {error}",
                layout.lock.display()
            ));
        }
    };
    match lock.try_lock() {
        Ok(()) => start::<T>(layout, lock),
        Err(TryLockError::WouldBlock) => {
            match transport::forward::<T>(layout, &lock, sendable(folder)) {
                Forwarded::Sent => Outcome::Forwarded,
                Forwarded::TookLock => start::<T>(layout, lock),
                Forwarded::Failed(error) => Outcome::Unanswered(error.to_string()),
            }
        }
        Err(TryLockError::Error(error)) => {
            Outcome::Unguarded(format!("cannot lock {}: {error}", layout.lock.display()))
        }
    }
}

/// The folder as request text. A folder that cannot travel is logged and
/// dropped, so the request only shows the window.
fn sendable(folder: Option<&Path>) -> Option<&str> {
    let folder = folder?;
    match proto::sendable_path(folder) {
        Ok(text) => Some(text),
        Err(reason) => {
            tracing::warn!(
                "cannot send the folder {} to the running instance: {reason}; \
                 asking it to show its window instead",
                folder.display()
            );
            None
        }
    }
}

/// Clear what a dead primary left, bind, and start the listener thread.
fn start<T: Transport>(layout: &Layout, lock: File) -> Outcome {
    let files = T::files(layout);
    // We hold the lock, so no live process owns these files.
    for file in &files {
        match std::fs::remove_file(file) {
            Ok(()) => tracing::info!("removed the stale file {}", file.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!("cannot remove {}: {error}", file.display()),
        }
    }
    let transport = match T::bind(layout) {
        Ok(transport) => transport,
        Err(error) => return Outcome::Unguarded(format!("cannot listen: {error}")),
    };
    let wake = transport.waker();
    let delivery = Delivery::default();
    let stop = Arc::new(AtomicBool::new(false));
    let spawned = std::thread::Builder::new()
        .name("instance-listener".into())
        .spawn({
            let delivery = delivery.clone();
            let stop = Arc::clone(&stop);
            move || transport::listen(&transport, &stop, &delivery)
        });
    match spawned {
        Ok(thread) => Outcome::Primary(Guard {
            delivery,
            stop,
            wake,
            thread: Some(thread),
            files,
            _lock: lock,
        }),
        Err(error) => {
            for file in &files {
                let _ = std::fs::remove_file(file);
            }
            Outcome::Unguarded(format!("cannot start the listener thread: {error}"))
        }
    }
}
