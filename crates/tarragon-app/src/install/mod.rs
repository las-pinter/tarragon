//! The installed copy of the program for one user.
//!
//! `~/.local/lib/tarragon/versions/<version>/` holds one program with its
//! license files. `~/.local/bin/tarragon` is a link to the active program, so
//! one rename of that link switches the version. A marker file in
//! `~/.local/lib/tarragon` says that the copy is installed and may replace
//! itself. The user data stays in the normal data folder.

pub(crate) mod backup;
pub mod command;
mod desktop;
mod import;

#[cfg(test)]
pub(crate) mod tests;

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use tarragon_core::paths::{DataPaths, unix_data_dir};

pub use desktop::Tools;
pub use import::Imported;

/// The program name, also the name of the link.
pub(crate) const PROGRAM: &str = "tarragon";
/// The files that belong to the program. Only the program itself must exist.
pub(crate) const PROGRAM_FILES: [&str; 4] =
    [PROGRAM, "LICENSE", "README.md", "THIRD-PARTY-LICENSES.html"];
/// The folder of the version folders.
const VERSIONS_DIRNAME: &str = "versions";
/// The file that marks an installed copy.
const MARKER: &str = "installed";
/// The file that names the version before the active one.
const PREVIOUS: &str = "previous";
/// The file that names the version a rollback left.
const SKIPPED: &str = "skipped";
/// The file one install, update, or uninstall holds locked.
const LOCK: &str = "lock";

/// Why an install step failed.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// The environment names no home folder.
    #[error("HOME is not set to an absolute path")]
    NoHome,
    /// A file operation failed.
    #[error("cannot {action} {path}: {source}")]
    Io {
        /// What was tried, such as `write`.
        action: &'static str,
        /// The path it was tried on.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The place of the program link holds something else.
    #[error("{0} exists and is not a link to an installed Tarragon; move it away first")]
    LinkTaken(PathBuf),
    /// There is no installed copy.
    #[error("Tarragon is not installed in {0}")]
    NotInstalled(PathBuf),
    /// Another install, update, or uninstall runs.
    #[error("another install or update is running")]
    Busy,
    /// The home path cannot be written into a desktop entry.
    #[error("the path {0} cannot be used in a menu entry")]
    BadPath(PathBuf),
    /// The database cannot be copied before the change.
    #[error("cannot save a copy of the database: {0}")]
    Backup(String),
    /// The data copy failed.
    #[error(transparent)]
    Import(#[from] import::ImportError),
    /// The installed app runs, or that cannot be told.
    #[error("{0}; close Tarragon and try again")]
    Hold(#[from] crate::instance::HoldError),
}

/// Give an I/O error its action and path.
fn io_error(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> InstallError {
    let path = path.to_path_buf();
    move |source| InstallError::Io {
        action,
        path,
        source,
    }
}

/// The places of an installed copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The folder with every version and the state files.
    lib: PathBuf,
    /// The link to the active program.
    link: PathBuf,
    /// The user's folder for desktop entries and icons (`XDG_DATA_HOME`).
    share: PathBuf,
    /// The folder of the user data of an installed copy.
    data_root: PathBuf,
}

impl Places {
    /// The places for the user of this process.
    ///
    /// # Errors
    ///
    /// Returns [`InstallError::NoHome`] when `HOME` is missing or relative.
    pub fn from_env() -> Result<Self, InstallError> {
        Self::from_values(std::env::var_os("HOME"), std::env::var_os("XDG_DATA_HOME"))
    }

    /// The places for the given `HOME` and `XDG_DATA_HOME`.
    fn from_values(
        home: Option<OsString>,
        xdg_data_home: Option<OsString>,
    ) -> Result<Self, InstallError> {
        let home = home
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())
            .ok_or(InstallError::NoHome)?;
        let data_root =
            unix_data_dir(xdg_data_home, Some(home.clone().into())).ok_or(InstallError::NoHome)?;
        // The data folder is one name below the shared folder.
        let share = data_root
            .parent()
            .map(Path::to_path_buf)
            .ok_or(InstallError::NoHome)?;
        let local = home.join(".local");
        Ok(Self {
            lib: local.join("lib").join(PROGRAM),
            link: local.join("bin").join(PROGRAM),
            share,
            data_root,
        })
    }

    /// The link that starts the active version.
    pub fn link(&self) -> &Path {
        &self.link
    }

    /// The folder of the user data.
    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    /// The database of the installed copy.
    pub(crate) fn db(&self) -> PathBuf {
        DataPaths::new(&self.data_root).db()
    }

    /// The folder with one folder for each version.
    fn versions(&self) -> PathBuf {
        self.lib.join(VERSIONS_DIRNAME)
    }

    /// The folder of one version.
    fn version_dir(&self, version: &str) -> PathBuf {
        self.versions().join(version)
    }

    /// The program of one version.
    pub(crate) fn program(&self, version: &str) -> PathBuf {
        self.version_dir(version).join(PROGRAM)
    }

    /// Refuse to go on without the marker of an installed copy.
    pub(crate) fn check_installed(&self) -> Result<(), InstallError> {
        if self.lib.join(MARKER).is_file() {
            Ok(())
        } else {
            Err(InstallError::NotInstalled(self.lib.clone()))
        }
    }

    /// Whether `program`, a path with links resolved, is an installed one.
    pub(crate) fn runs(&self, program: &Path) -> bool {
        self.check_installed().is_ok()
            && fs::canonicalize(self.versions()).is_ok_and(|versions| program.starts_with(versions))
    }

    /// A path for unfinished work, on the same disk as the versions.
    pub(crate) fn scratch(&self, kind: &str) -> PathBuf {
        self.versions()
            .join(format!(".{kind}-{}", std::process::id()))
    }

    /// The version a rollback left.
    pub(crate) fn skipped(&self) -> Option<String> {
        let name = fs::read_to_string(self.lib.join(SKIPPED)).ok()?;
        Some(name.trim().to_owned())
    }

    /// Keep the version a rollback left, or forget it. The version is already
    /// changed then, so a failure is only logged.
    pub(crate) fn set_skipped(&self, version: Option<&str>) {
        let path = self.lib.join(SKIPPED);
        let done = match version {
            Some(version) => write_file(&path, version.as_bytes()),
            None => remove_file(&path),
        };
        if let Err(error) = done {
            tracing::warn!("cannot keep the skipped version: {error}");
        }
    }

    /// The version the link points to. `None` when there is no link, or when
    /// it points to anything but an installed version.
    pub(crate) fn active(&self) -> Option<String> {
        let target = fs::read_link(&self.link).ok()?;
        let dir = target.strip_prefix(self.versions()).ok()?;
        let version = dir.parent()?.to_str()?;
        (dir.file_name()? == PROGRAM && !version.is_empty() && !version.contains('/'))
            .then(|| version.to_owned())
    }

    /// Refuse a link place that holds something the installer did not make.
    pub(crate) fn check_link(&self) -> Result<(), InstallError> {
        match fs::symlink_metadata(&self.link) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error("read", &self.link)(error)),
            Ok(_) if self.active().is_some() => Ok(()),
            Ok(_) => Err(InstallError::LinkTaken(self.link.clone())),
        }
    }

    /// Take the lock that keeps two installs or updates apart.
    pub(crate) fn lock(&self) -> Result<File, InstallError> {
        let path = self.lib.join(LOCK);
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(io_error("open", &path))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(InstallError::Busy),
            Err(TryLockError::Error(error)) => Err(io_error("lock", &path)(error)),
        }
    }

    /// Make `version` the active one. The new link replaces the old one in one
    /// rename, so there is always a working link. That rename comes last, so a
    /// failure leaves the active version.
    pub(crate) fn switch_to(&self, version: &str) -> Result<(), InstallError> {
        self.check_link()?;
        let before = self.active().filter(|before| before != version);
        if let Some(bin) = self.link.parent() {
            fs::create_dir_all(bin).map_err(io_error("create", bin))?;
        }
        let fresh = self
            .link
            .with_file_name(format!(".{PROGRAM}-{}", std::process::id()));
        remove_file(&fresh)?;
        std::os::unix::fs::symlink(self.program(version), &fresh)
            .map_err(io_error("create", &fresh))?;
        let previous = self.lib.join(PREVIOUS);
        let switched = before
            .map_or(Ok(()), |before| write_file(&previous, before.as_bytes()))
            .and_then(|()| fs::rename(&fresh, &self.link).map_err(io_error("replace", &self.link)));
        if switched.is_err() {
            let _ = fs::remove_file(&fresh);
        }
        switched
    }

    /// Move the finished folder `fresh` to the place of `version`. An older
    /// folder of that version is moved aside first and then removed.
    pub(crate) fn put_version(&self, fresh: &Path, version: &str) -> Result<(), InstallError> {
        let target = self.version_dir(version);
        let old = self.scratch("old");
        remove_dir(&old)?;
        let had_old = match fs::rename(&target, &old) {
            Ok(()) => true,
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(error) => return Err(io_error("move", &target)(error)),
        };
        if let Err(error) = fs::rename(fresh, &target) {
            if had_old {
                let _ = fs::rename(&old, &target);
            }
            return Err(io_error("create", &target)(error));
        }
        remove_dir(&old)
    }

    /// The version before the active one, when its program is still there.
    pub(crate) fn previous(&self) -> Option<String> {
        let name = fs::read_to_string(self.lib.join(PREVIOUS)).ok()?;
        let name = name.trim();
        (!name.is_empty() && !name.contains('/') && self.program(name).is_file())
            .then(|| name.to_owned())
    }

    /// Remove everything but the active and the previous version. A leftover
    /// costs only disk space, so a failure is logged.
    pub(crate) fn prune_versions(&self) {
        let keep = [self.active(), self.previous()];
        let Ok(entries) = fs::read_dir(self.versions()) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if keep.iter().flatten().any(|kept| name == kept.as_str()) {
                continue;
            }
            // A killed download leaves a file.
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            let removed = if is_dir {
                fs::remove_dir_all(entry.path())
            } else {
                fs::remove_file(entry.path())
            };
            if let Err(error) = removed {
                tracing::warn!("cannot remove {}: {error}", entry.path().display());
            }
        }
    }
}

/// What an install did.
#[derive(Debug)]
pub struct Installed {
    /// The data copy, when one was asked for.
    pub imported: Option<Imported>,
    /// Whether the menu entry also offers Tarragon for folders.
    pub opens_folders: bool,
}

/// Install the program in `source` as `version` and make it the active one.
///
/// `import` names a portable copy whose data is copied first, so a refused
/// copy leaves nothing installed. The database is copied before another
/// version becomes active. `hold` keeps an instance from starting on a
/// database.
///
/// # Errors
///
/// Returns [`InstallError`] when a step fails. The active version stays as it
/// was, unless the failed step is the menu entry, which comes last.
pub fn install(
    places: &Places,
    source: &Path,
    version: &str,
    import: Option<&Path>,
    tools: &Tools<'_>,
    hold: import::HoldFn<'_>,
) -> Result<Installed, InstallError> {
    places.check_link()?;
    let entry = desktop::entry_text(&places.link, true)?;
    let versions = places.versions();
    fs::create_dir_all(&versions).map_err(io_error("create", &versions))?;
    let _lock = places.lock()?;
    import::remove_leftovers(&places.data_root);
    if places.active().is_some_and(|active| active != version) {
        backup::back_up(&places.db())?;
    }
    let imported = import
        .map(|folder| import::import(folder, &places.data_root, hold))
        .transpose()?;
    copy_program(places, source, version)?;
    let marker = places.lib.join(MARKER);
    write_file(
        &marker,
        b"This copy of Tarragon was installed and updates itself.\n",
    )?;
    places.switch_to(version)?;
    places.set_skipped(None);
    places.prune_versions();
    let opens_folders = desktop::add(places, &entry, tools)?;
    Ok(Installed {
        imported,
        opens_folders,
    })
}

/// Copy the program files of `source` into the folder of `version`. The
/// folder appears with all its files or not at all. A program that installs
/// itself from that folder is in place already, and moving it would break the
/// link for a moment.
fn copy_program(places: &Places, source: &Path, version: &str) -> Result<(), InstallError> {
    let in_place = fs::canonicalize(places.version_dir(version))
        .is_ok_and(|target| fs::canonicalize(source).is_ok_and(|source| source == target));
    if in_place {
        return Ok(());
    }
    let fresh = places.scratch("new");
    remove_dir(&fresh)?;
    let made = (|| {
        fs::create_dir(&fresh).map_err(io_error("create", &fresh))?;
        for name in PROGRAM_FILES {
            let from = source.join(name);
            // A build folder has the program alone.
            if name != PROGRAM && !from.is_file() {
                continue;
            }
            let to = fresh.join(name);
            fs::copy(&from, &to)
                .and_then(|_| File::open(&to)?.sync_all())
                .map_err(io_error("copy", &from))?;
        }
        places.put_version(&fresh, version)
    })();
    if made.is_err() {
        let _ = fs::remove_dir_all(&fresh);
    }
    made
}

/// Remove the installed copy. The user data stays.
///
/// # Errors
///
/// Returns [`InstallError::NotInstalled`] without an installed copy,
/// [`InstallError::Hold`] when the app runs, and [`InstallError::Io`] when a
/// file cannot be removed.
pub fn uninstall(
    places: &Places,
    tools: &Tools<'_>,
    hold: import::HoldFn<'_>,
) -> Result<(), InstallError> {
    places.check_installed()?;
    let lock = places.lock()?;
    let _held = hold(&places.db())?;
    // Something else in the place of the link belongs to the user.
    if places.active().is_some() {
        remove_file(&places.link)?;
    }
    desktop::remove(places, tools)?;
    remove_dir(&places.versions())?;
    remove_file(&places.lib.join(PREVIOUS))?;
    remove_file(&places.lib.join(SKIPPED))?;
    // The marker goes after the rest, so a failed uninstall can run again.
    remove_file(&places.lib.join(MARKER))?;
    drop(lock);
    remove_file(&places.lib.join(LOCK))?;
    match fs::remove_dir(&places.lib) {
        Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
        other => other.map_err(io_error("remove", &places.lib)),
    }
}

/// Write a file through a temporary name, so a reader never sees half of it.
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), InstallError> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".new-{}", std::process::id()));
    let fresh = path.with_file_name(name);
    let written = fs::write(&fresh, bytes).and_then(|()| fs::rename(&fresh, path));
    written.map_err(|error| {
        let _ = fs::remove_file(&fresh);
        io_error("write", path)(error)
    })
}

/// Remove a file. A missing one is fine.
fn remove_file(path: &Path) -> Result<(), InstallError> {
    gone(fs::remove_file(path)).map_err(io_error("remove", path))
}

/// Remove a folder and what it holds. A missing one is fine.
fn remove_dir(path: &Path) -> Result<(), InstallError> {
    gone(fs::remove_dir_all(path)).map_err(io_error("remove", path))
}

/// Take "not found" as done.
fn gone(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}
