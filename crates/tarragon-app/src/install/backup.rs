//! The copy of the database from before a change of the version.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tarragon_db::Database;

use super::InstallError;

/// The copy of the database from before the last update.
const BACKUP_FILENAME: &str = "tarragon-before-update.db";

/// The copy of the database at `db` from before the last update.
pub(crate) fn backup_path(db: &Path) -> PathBuf {
    db.with_file_name(BACKUP_FILENAME)
}

/// A file or folder that goes when the work ends.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Copy the database, so a rollback after a change of its form can use the
/// copy. An app that never ran has none.
pub(crate) fn back_up(db: &Path) -> Result<(), InstallError> {
    if !db.is_file() {
        return Ok(());
    }
    let failed = |error: &dyn std::fmt::Display| InstallError::Backup(error.to_string());
    let fresh =
        Scratch(db.with_file_name(format!(".{BACKUP_FILENAME}.new-{}", std::process::id())));
    match fs::remove_file(&fresh.0) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(failed(&error)),
        _ => {}
    }
    Database::open(db)
        .and_then(|open| open.copy_to(&fresh.0))
        .map_err(|error| failed(&error))?;
    fs::rename(&fresh.0, backup_path(db)).map_err(|error| failed(&error))
}
