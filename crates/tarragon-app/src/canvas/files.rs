//! The namings and disk work the canvas store does.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tarragon_canvas::{is_temp_name, temp_path};
use tarragon_core::file_name::{copy_name, validate_file_stem};

use super::{CANVAS_EXTENSION, STALE_TEMP_AGE, StoreError};

/// The free "name copy" path beside `path`.
pub(super) fn copy_path(path: &Path) -> PathBuf {
    let parent = parent_of(path);
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(CANVAS_EXTENSION);
    let copy = copy_name(name, |candidate| parent.join(candidate).exists());
    parent.join(copy)
}

/// The folder that holds `path`, or the current folder for a bare name.
pub(super) fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// The canvas name of `path`.
pub(super) fn name_of(path: &Path) -> String {
    path.file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_owned()
}

/// The file name for a canvas named `name`.
pub(crate) fn file_name(name: &str) -> String {
    format!("{name}.{CANVAS_EXTENSION}")
}

/// The canvas path for `name` in `folder`, refused when the name would leave
/// the folder.
pub(super) fn target_in(folder: &Path, name: &str) -> Result<PathBuf, StoreError> {
    check_name(name)?;
    let target = folder.join(file_name(name));
    if parent_of(&target) != folder {
        return Err(StoreError::InvalidName {
            name: name.to_owned(),
        });
    }
    Ok(target)
}

/// Copy `from` to `to` through a temp file, so a kill leaves no half copy.
/// A file at `to` is never replaced: the copy then fails with
/// `AlreadyExists` and leaves no temp file.
pub(super) fn copy_atomic(from: &Path, to: &Path) -> std::io::Result<()> {
    let temp = temp_path(to);
    let result = std::fs::copy(from, &temp).and_then(|_| {
        crate::fileops::move_without_replace(&temp, to).map_err(|failed| failed.source)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Remove the temp files in `folder` that are older than [`STALE_TEMP_AGE`].
pub(super) fn sweep_temps(folder: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !is_temp_name(&name.to_string_lossy()) {
            continue;
        }
        let path = entry.path();
        let stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| {
                now.duration_since(modified)
                    .is_ok_and(|age| age >= STALE_TEMP_AGE)
            });
        if stale && let Err(error) = std::fs::remove_file(&path) {
            tracing::warn!(
                "cannot remove the stale canvas temp {}: {error}",
                path.display()
            );
        }
    }
}

/// Refuse a name that cannot be a portable file stem.
fn check_name(name: &str) -> Result<(), StoreError> {
    let invalid = || StoreError::InvalidName {
        name: name.to_owned(),
    };
    // The shared rules cover the empty, dot, edge, and length cases; these are
    // the extra characters Windows refuses in a file name.
    if name
        .chars()
        .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err(invalid());
    }
    validate_file_stem(name, CANVAS_EXTENSION, |_| false).map_err(|_| invalid())
}
