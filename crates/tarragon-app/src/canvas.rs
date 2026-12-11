//! The canvas store: the managed folder, the external list, and autosave.
//!
//! A canvas is one `.tcanvas` file. The managed folder is
//! `<data root>/canvases`; a canvas opened or saved anywhere else is listed in
//! the settings key [`EXTERNAL_KEY`] and stays listed when its file goes
//! missing.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tarragon_canvas::{Canvas, Document};
use tarragon_core::path_key::path_key;
use tarragon_db::Database;

use crate::fileops::{self, FileOpError};

pub mod autosave;
pub(crate) mod files;

use self::files::{copy_atomic, copy_path, name_of, parent_of, sweep_temps, target_in};

/// The managed canvas folder under the data root.
pub const CANVAS_DIRNAME: &str = "canvases";
/// The canvas file extension, without the dot.
pub const CANVAS_EXTENSION: &str = "tcanvas";
/// The settings key that holds the canvases kept outside the managed folder.
pub const EXTERNAL_KEY: &str = "canvas_external";
/// The settings key that keeps a corrupt external list for a later look.
pub const EXTERNAL_BACKUP_KEY: &str = "canvas_external_broken";
/// How long a leftover temp file waits before the store sweeps it.
pub const STALE_TEMP_AGE: Duration = Duration::from_secs(3600);

/// One canvas the side panel lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanvasEntry {
    /// The file path.
    pub path: PathBuf,
    /// The canvas name: the file stem.
    pub name: String,
    /// Whether the file lives outside the managed folder.
    pub external: bool,
    /// Whether the file is gone. Only an external entry can be missing.
    pub missing: bool,
}

/// Why a canvas store action failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The canvas file could not be read or written.
    #[error(transparent)]
    Canvas(#[from] tarragon_canvas::CanvasError),
    /// A settings read or write failed.
    #[error(transparent)]
    Db(#[from] tarragon_db::DbError),
    /// The external list could not be written.
    #[error("cannot write the external canvas list: {0}")]
    Json(#[from] serde_json::Error),
    /// A canvas name is not valid.
    #[error("canvas name {name:?} is not valid")]
    InvalidName {
        /// The refused name.
        name: String,
    },
    /// A canvas with that name already exists.
    #[error("the canvas {} already exists", .0.display())]
    NameTaken(PathBuf),
    /// The managed folder cannot be created.
    #[error("cannot create {}: {source}", .path.display())]
    Create {
        /// The folder path.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// The managed folder or an entry cannot be read.
    #[error("cannot read {}: {source}", .path.display())]
    List {
        /// The path that failed.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// A duplicate could not be copied.
    #[error("cannot copy {} to {}: {source}", .from.display(), .to.display())]
    Copy {
        /// The source file.
        from: PathBuf,
        /// The copy.
        to: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// A rename failed.
    #[error("cannot rename {} to {}: {source}", .from.display(), .to.display())]
    Rename {
        /// The old path.
        from: PathBuf,
        /// The new path.
        to: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// The trash refused a canvas.
    #[error("cannot move {} to the trash: {source}", .path.display())]
    Trash {
        /// The canvas path.
        path: PathBuf,
        /// The cause, boxed to keep the error small.
        #[source]
        source: Box<FileOpError>,
    },
}

/// The function that moves paths to the trash; tests replace it.
pub(crate) type TrashOp = fn(&[PathBuf]) -> Vec<(PathBuf, FileOpError)>;

/// The canvas files: the managed folder and the external list.
#[derive(Clone)]
pub struct CanvasStore {
    root: PathBuf,
    db: Arc<Database>,
    trash: TrashOp,
}

impl CanvasStore {
    /// A store whose managed folder is `<data_root>/canvases`.
    #[must_use]
    pub fn new(data_root: impl Into<PathBuf>, db: Arc<Database>) -> Self {
        Self::build(data_root, db, fileops::trash)
    }

    /// The store tests use, with the trash replaced.
    #[cfg(test)]
    pub(crate) fn with_trash(
        data_root: impl Into<PathBuf>,
        db: Arc<Database>,
        trash: TrashOp,
    ) -> Self {
        Self::build(data_root, db, trash)
    }

    fn build(data_root: impl Into<PathBuf>, db: Arc<Database>, trash: TrashOp) -> Self {
        let root = data_root.into().join(CANVAS_DIRNAME);
        sweep_temps(&root, SystemTime::now());
        Self { root, db, trash }
    }

    /// The managed folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// List the managed canvases and the external ones, by name.
    ///
    /// An external canvas whose file is gone stays listed with
    /// [`CanvasEntry::missing`] set; nothing is pruned.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::List`] when the managed folder cannot be read and
    /// [`StoreError::Db`] when the external list cannot be read.
    pub fn list(&self) -> Result<Vec<CanvasEntry>, StoreError> {
        let mut entries = Vec::new();
        match std::fs::read_dir(&self.root) {
            Ok(dir) => {
                for entry in dir {
                    let entry = entry.map_err(|source| StoreError::List {
                        path: self.root.clone(),
                        source,
                    })?;
                    let path = entry.path();
                    let is_canvas = path.extension().and_then(OsStr::to_str)
                        == Some(CANVAS_EXTENSION)
                        && path.is_file();
                    if is_canvas {
                        entries.push(CanvasEntry {
                            name: name_of(&path),
                            path,
                            external: false,
                            missing: false,
                        });
                    }
                }
            }
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(StoreError::List {
                    path: self.root.clone(),
                    source,
                });
            }
        }
        for path in self.externals()? {
            if self.is_managed(&path) {
                continue;
            }
            entries.push(CanvasEntry {
                name: name_of(&path),
                missing: !path.is_file(),
                path,
                external: true,
            });
        }
        entries.sort_by_cached_key(|entry| (entry.name.to_lowercase(), entry.path.clone()));
        Ok(entries)
    }

    /// Create an empty canvas named `name` in the managed folder.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::InvalidName`] for a name that cannot be a file
    /// stem, [`StoreError::NameTaken`] when the file exists,
    /// [`StoreError::Create`] when the folder cannot be made or the new file
    /// cannot be moved into place, and [`StoreError::Canvas`] when the new
    /// file cannot be written.
    pub fn create(&self, name: &str) -> Result<PathBuf, StoreError> {
        let path = target_in(&self.root, name)?;
        std::fs::create_dir_all(&self.root).map_err(|source| StoreError::Create {
            path: self.root.clone(),
            source,
        })?;
        // Write the empty canvas beside the target, then move it in without
        // replacing a file that appeared in between. No half-written or empty
        // canvas is ever visible under the name.
        let temp = tarragon_canvas::temp_path(&path);
        if let Err(error) = tarragon_canvas::save(&Canvas::default(), &temp) {
            let _ = std::fs::remove_file(&temp);
            return Err(error.into());
        }
        if let Err(failed) = fileops::move_without_replace(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            if failed.source.kind() == std::io::ErrorKind::AlreadyExists {
                return Err(StoreError::NameTaken(path));
            }
            return Err(StoreError::Create {
                path,
                source: failed.source,
            });
        }
        Ok(path)
    }

    /// Rename the canvas at `path` to `new_name`, keeping its folder.
    ///
    /// The move never replaces a file at the target, except on a file system
    /// without hard links, where it checks first and a file that appears in
    /// between is replaced.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::InvalidName`], [`StoreError::NameTaken`], and
    /// [`StoreError::Rename`] when the file cannot move.
    pub fn rename(&self, path: &Path, new_name: &str) -> Result<PathBuf, StoreError> {
        let parent = parent_of(path);
        let target = target_in(parent, new_name)?;
        if target == path {
            return Ok(path.to_path_buf());
        }
        crate::fileops::move_without_replace(path, &target).map_err(|failed| {
            if failed.source.kind() == std::io::ErrorKind::AlreadyExists {
                StoreError::NameTaken(target.clone())
            } else {
                StoreError::Rename {
                    from: path.to_path_buf(),
                    to: target.clone(),
                    source: failed.source,
                }
            }
        })?;
        self.replace_in_list(path, &target, "rename");
        Ok(target)
    }

    /// Copy the canvas at `path` beside it as "name copy", "name copy 2", ...
    ///
    /// The copy never replaces a file: when another process takes the chosen
    /// name first, the next free name is used.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Copy`] when the copy fails.
    pub fn duplicate(&self, path: &Path) -> Result<PathBuf, StoreError> {
        // A name taken between the choice and the copy gets the next one; a
        // few tries are enough, since each one sees the files of the last.
        let mut attempt = 0;
        loop {
            attempt += 1;
            let target = copy_path(path);
            match copy_atomic(path, &target) {
                Ok(()) => {
                    self.keep_in_list(&target, "duplicate");
                    return Ok(target);
                }
                Err(source)
                    if source.kind() == std::io::ErrorKind::AlreadyExists && attempt < 3 => {}
                Err(source) => {
                    return Err(StoreError::Copy {
                        from: path.to_path_buf(),
                        to: target,
                        source,
                    });
                }
            }
        }
    }

    /// Move the canvas at `path` to the system trash and forget it.
    ///
    /// The images a canvas refers to are never touched. A file that is already
    /// gone counts as done.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Trash`] when the trash refuses the file.
    pub fn delete(&self, path: &Path) -> Result<(), StoreError> {
        let failures = (self.trash)(&[path.to_path_buf()]);
        if let Some((failed, source)) = failures.into_iter().next() {
            return Err(StoreError::Trash {
                path: failed,
                source: Box::new(source),
            });
        }
        self.drop_from_list(path, "delete");
        Ok(())
    }

    /// Load the canvas at `path` into an undoable document.
    ///
    /// A canvas outside the managed folder joins the external list. A list that
    /// cannot be written is logged and does not fail the load.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Canvas`] when the file cannot be read.
    pub fn load(&self, path: &Path) -> Result<Document, StoreError> {
        // Only the managed folder is the app's to clean. A canvas elsewhere
        // lives in a folder the app does not own.
        if parent_of(path) == self.root.as_path() {
            sweep_temps(&self.root, SystemTime::now());
        }
        let canvas = tarragon_canvas::load(path)?;
        self.keep_in_list(path, "load");
        Ok(Document::new(canvas))
    }

    /// Save `document` at `path`.
    ///
    /// A canvas outside the managed folder joins the external list. A list that
    /// cannot be written is logged and does not fail the save.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Canvas`] when the file cannot be written.
    pub fn save(&self, document: &Document, path: &Path) -> Result<(), StoreError> {
        tarragon_canvas::save(document.canvas(), path)?;
        self.keep_in_list(path, "save");
        Ok(())
    }

    /// Add `path` to the external list when it is outside the managed folder.
    ///
    /// Returns whether the path is external. A path that is not valid UTF-8 is
    /// stored lossily, so it may read back as missing.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::Db`] or [`StoreError::Json`] when the list cannot
    /// be written.
    pub fn remember(&self, path: &Path) -> Result<bool, StoreError> {
        if self.is_managed(path) {
            return Ok(false);
        }
        let mut paths = self.externals()?;
        let key = path_key(path);
        if !paths.iter().any(|known| path_key(known) == key) {
            paths.push(path.to_path_buf());
            self.set_externals(&paths)?;
        }
        Ok(true)
    }

    /// Add `path` to the external list, logging a list failure.
    fn keep_in_list(&self, path: &Path, action: &str) {
        if let Err(error) = self.remember(path) {
            tracing::warn!("cannot record the canvas {action} in the external list: {error}");
        }
    }

    /// Point the external list at `new` in place of `old`, logging a failure.
    fn replace_in_list(&self, old: &Path, new: &Path, action: &str) {
        if let Err(error) = self.replace_external(old, new) {
            tracing::warn!("cannot update the external list after a canvas {action}: {error}");
        }
    }

    /// Drop `path` from the external list, logging a failure.
    fn drop_from_list(&self, path: &Path, action: &str) {
        if let Err(error) = self.forget_external(path) {
            tracing::warn!(
                "cannot drop the canvas from the external list after a {action}: {error}"
            );
        }
    }

    /// Whether `path` sits directly in the managed folder.
    #[must_use]
    pub fn is_managed(&self, path: &Path) -> bool {
        path.parent() == Some(self.root.as_path())
    }

    /// Read the external list, newest last. A corrupt value reads as empty, its
    /// text is kept under [`EXTERNAL_BACKUP_KEY`], and the failure is logged.
    fn externals(&self) -> Result<Vec<PathBuf>, StoreError> {
        let Some(text) = self.db.setting(EXTERNAL_KEY)? else {
            return Ok(Vec::new());
        };
        match serde_json::from_str::<Vec<String>>(&text) {
            Ok(paths) => Ok(paths.into_iter().map(PathBuf::from).collect()),
            Err(error) => {
                tracing::warn!("cannot read the external canvas list: {error}");
                self.db.set_setting(EXTERNAL_BACKUP_KEY, &text)?;
                Ok(Vec::new())
            }
        }
    }

    /// Write the external list as a JSON array of path strings.
    fn set_externals(&self, paths: &[PathBuf]) -> Result<(), StoreError> {
        let texts: Vec<String> = paths.iter().map(|path| path_key(path)).collect();
        let text = serde_json::to_string(&texts)?;
        self.db.set_setting(EXTERNAL_KEY, &text)?;
        Ok(())
    }

    /// Replace `old` with `new` in the external list when `old` is there.
    fn replace_external(&self, old: &Path, new: &Path) -> Result<(), StoreError> {
        let mut paths = self.externals()?;
        let old_key = path_key(old);
        let mut changed = false;
        for path in &mut paths {
            if path_key(path) == old_key {
                *path = new.to_path_buf();
                changed = true;
            }
        }
        if changed {
            self.set_externals(&paths)?;
        }
        Ok(())
    }

    /// Drop `path` from the external list.
    fn forget_external(&self, path: &Path) -> Result<(), StoreError> {
        let mut paths = self.externals()?;
        let key = path_key(path);
        let before = paths.len();
        paths.retain(|known| path_key(known) != key);
        if paths.len() != before {
            self.set_externals(&paths)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
