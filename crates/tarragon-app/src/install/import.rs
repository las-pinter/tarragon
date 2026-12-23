//! Copy the data of a portable copy into the data folder of the user.
//!
//! The portable copy is only read. Its files are copied as plain files and
//! never opened as a database, because `SQLite` writes beside a database it
//! only reads. The copy is made under a temporary name and then renamed, so a
//! failed copy leaves no half data.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use tarragon_core::path_key::path_key;
use tarragon_core::paths::{DB_FILENAME, DataPaths, PORTABLE_DIRNAME};
use tarragon_db::settings::{SettingKey, SettingValue, Settings, SettingsError};
use tarragon_db::{Database, DbError};

use crate::instance::{Hold, HoldError};

/// The name of a temporary copy, before the process id.
const FRESH_PREFIX: &str = ".tarragon-import-";

/// How the lock of the instance on a database is held.
pub type HoldFn<'a> = &'a dyn Fn(&Path) -> Result<Hold, HoldError>;

/// Why the data copy failed.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// The folder holds no Tarragon data.
    #[error("{0} is not a portable Tarragon folder: it has no data/{DB_FILENAME}")]
    NoData(PathBuf),
    /// The user has data already.
    #[error("{0} already holds data, and an import never writes over it; move it away first")]
    TargetExists(PathBuf),
    /// The user data folder is inside the portable data folder.
    #[error("{0} is inside the folder to import")]
    Nested(PathBuf),
    /// The portable copy runs, or that cannot be told.
    #[error("cannot import from {folder}: {source}; close that copy and try again")]
    Hold {
        /// The portable folder.
        folder: PathBuf,
        /// The cause.
        #[source]
        source: HoldError,
    },
    /// A file cannot be copied.
    #[error("cannot copy {path}: {source}")]
    Copy {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The copied database cannot be used.
    #[error("cannot use the copied database: {0}")]
    Db(#[from] DbError),
    /// The cache folder setting cannot be changed.
    #[error("cannot change the cache folder setting: {0}")]
    Settings(#[from] SettingsError),
}

/// What an import copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// The number of files.
    pub files: u64,
    /// Their size in bytes.
    pub bytes: u64,
    /// The thumbnail folder outside the portable data that both copies now
    /// share, when the user had chosen one.
    pub shared_cache: Option<PathBuf>,
}

/// Name the path of a failed copy.
fn copy_error(path: &Path) -> impl FnOnce(io::Error) -> ImportError {
    let path = path.to_path_buf();
    move |source| ImportError::Copy { path, source }
}

/// Copy the data of the portable copy in `folder` to `target`.
///
/// # Errors
///
/// Returns [`ImportError`]. The portable copy never changes, and `target` is
/// either complete or as it was.
pub(super) fn import(
    folder: &Path,
    target: &Path,
    hold: HoldFn<'_>,
) -> Result<Imported, ImportError> {
    let source = find_source(folder)?;
    check_target(target)?;
    let parent = target.parent().unwrap_or(target);
    fs::create_dir_all(parent).map_err(copy_error(parent))?;
    let real_parent = fs::canonicalize(parent).map_err(copy_error(parent))?;
    if real_parent.starts_with(&source) {
        return Err(ImportError::Nested(target.to_path_buf()));
    }
    // Held until the copy is done, so the portable copy cannot start.
    let _held = hold(&source.join(DB_FILENAME)).map_err(|source| ImportError::Hold {
        folder: folder.to_path_buf(),
        source,
    })?;
    let fresh = Fresh(parent.join(format!("{FRESH_PREFIX}{}", std::process::id())));
    let mut imported = Imported {
        files: 0,
        bytes: 0,
        shared_cache: None,
    };
    copy_tree(&source, &fresh.0, &mut imported)?;
    imported.shared_cache = adjust(&fresh.0, &source, target)?;
    // A rename replaces an empty folder only. When the app made its data
    // folder in the meantime, this fails and that data stays.
    fs::rename(&fresh.0, target).map_err(|error| match error.kind() {
        ErrorKind::DirectoryNotEmpty => ImportError::TargetExists(target.to_path_buf()),
        _ => copy_error(target)(error),
    })?;
    Ok(imported)
}

/// Remove the temporary copies of imports that were killed. The caller holds
/// the install lock, so no other import runs.
pub(super) fn remove_leftovers(target: &Path) {
    let Some(entries) = target.parent().and_then(|parent| fs::read_dir(parent).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let ours = name
            .to_str()
            .and_then(|name| name.strip_prefix(FRESH_PREFIX))
            .is_some_and(|id| id.parse::<u32>().is_ok());
        if ours && let Err(error) = fs::remove_dir_all(entry.path()) {
            tracing::warn!("cannot remove {}: {error}", entry.path().display());
        }
    }
}

/// The temporary copy. It is removed when the import ends early.
struct Fresh(PathBuf);

impl Drop for Fresh {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The data folder for a portable folder, or for its `data` folder. The path
/// has the form the portable copy itself uses: the folder of the program with
/// links resolved, then the name of the data folder.
fn find_source(folder: &Path) -> Result<PathBuf, ImportError> {
    let none = || ImportError::NoData(folder.to_path_buf());
    let real = |path: &Path| fs::canonicalize(path).map_err(|_| none());
    let portable = folder.join(PORTABLE_DIRNAME);
    if portable.join(DB_FILENAME).is_file() {
        return Ok(real(folder)?.join(PORTABLE_DIRNAME));
    }
    if folder
        .file_name()
        .is_some_and(|name| name == PORTABLE_DIRNAME)
        && folder.join(DB_FILENAME).is_file()
    {
        let parent = folder.parent().filter(|path| !path.as_os_str().is_empty());
        return Ok(real(parent.unwrap_or(Path::new(".")))?.join(PORTABLE_DIRNAME));
    }
    Err(none())
}

/// Refuse a target that holds anything.
fn check_target(target: &Path) -> Result<(), ImportError> {
    match fs::read_dir(target) {
        Ok(mut entries) => match entries.next() {
            None => Ok(()),
            Some(_) => Err(ImportError::TargetExists(target.to_path_buf())),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(copy_error(target)(error)),
    }
}

/// Copy a folder with all it holds. A link is followed, so a cache on another
/// disk is copied too. A link that leads back into itself ends in an error of
/// the system.
fn copy_tree(from: &Path, to: &Path, done: &mut Imported) -> Result<(), ImportError> {
    fs::create_dir(to).map_err(copy_error(to))?;
    for entry in fs::read_dir(from).map_err(copy_error(from))? {
        let entry = entry.map_err(copy_error(from))?;
        let name = entry.file_name();
        // The shared memory file is only valid beside the running program.
        if name == format!("{DB_FILENAME}-shm").as_str() {
            continue;
        }
        let path = entry.path();
        let meta = fs::metadata(&path).map_err(copy_error(&path))?;
        let target = to.join(&name);
        if meta.is_dir() {
            copy_tree(&path, &target, done)?;
        } else if meta.is_file() {
            done.bytes += fs::copy(&path, &target).map_err(copy_error(&path))?;
            done.files += 1;
            // The canvas list shows the file times.
            if let Ok(modified) = meta.modified() {
                let _ = File::options()
                    .write(true)
                    .open(&target)
                    .and_then(|file| file.set_modified(modified));
            }
        }
    }
    Ok(())
}

/// Make the copied database in `fresh` fit its place in `target`. Gives the
/// thumbnail folder when it is outside the copied data.
fn adjust(fresh: &Path, source: &Path, target: &Path) -> Result<Option<PathBuf>, ImportError> {
    let db = Database::open(DataPaths::new(fresh).db())?;
    db.initialize()?;
    db.relocate_cache_links(&path_key(source), &path_key(target))?;
    let settings = Settings::new(&db);
    let SettingValue::Text(text) = settings.get(SettingKey::CacheDir)? else {
        return Ok(None);
    };
    if text.is_empty() {
        return Ok(None);
    }
    let cache = PathBuf::from(text);
    let real = fs::canonicalize(&cache).unwrap_or_else(|_| cache.clone());
    let inside = cache
        .strip_prefix(source)
        .or_else(|_| real.strip_prefix(source));
    match inside {
        Ok(rest) => {
            let moved = target.join(rest).to_string_lossy().into_owned();
            settings.set(SettingKey::CacheDir, SettingValue::Text(moved))?;
            Ok(None)
        }
        Err(_) => Ok(Some(cache)),
    }
}
