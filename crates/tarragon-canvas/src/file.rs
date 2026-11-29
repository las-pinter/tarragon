//! The `.tcanvas` file: load and atomic save.
//!
//! The file is JSON with a `format` version and an `items` list. This build
//! writes version 1 and refuses a higher version without touching the file.
//! A save writes a temp file in the same folder and renames it over the old
//! file, so a kill leaves either the old save or the new one. There is no
//! fsync: a power loss can lose the last save, as with the cache.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::CanvasError;
use crate::model::{Canvas, Item, ItemKind};

/// The format version this build writes and the newest it reads.
pub const FORMAT_VERSION: u32 = 1;

/// The part of a file that names its format version.
#[derive(Deserialize)]
struct Header {
    format: u32,
}

/// A file read whole.
#[derive(Deserialize)]
struct Document {
    #[serde(default)]
    items: Vec<Item>,
}

/// A canvas ready to write.
#[derive(Serialize)]
struct DocumentRef<'a> {
    format: u32,
    items: &'a [Item],
}

/// Load the canvas at `path`.
///
/// # Errors
///
/// Returns [`CanvasError::Io`] when the file cannot be read,
/// [`CanvasError::Json`] when it is not this JSON shape, and
/// [`CanvasError::NewerFormat`] when its `format` is newer than
/// [`FORMAT_VERSION`]. A refused file is left untouched.
pub fn load(path: &Path) -> Result<Canvas, CanvasError> {
    let bytes = std::fs::read(path).map_err(|source| CanvasError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let header: Header = serde_json::from_slice(&bytes)?;
    if header.format > FORMAT_VERSION {
        return Err(CanvasError::NewerFormat {
            found: header.format,
            supported: FORMAT_VERSION,
        });
    }
    let document: Document = serde_json::from_slice(&bytes)?;
    Ok(Canvas {
        items: document.items,
    })
}

/// Save `canvas` at `path` through a temp file and an atomic rename.
///
/// # Errors
///
/// Returns [`CanvasError::NonFinite`] when an item holds a NaN or an infinity,
/// which JSON cannot store, [`CanvasError::Json`] when the canvas cannot be
/// serialized, and [`CanvasError::Io`] when the temp file or the rename fails.
/// A failed write removes its temp file and leaves an old file at `path` as it
/// was.
pub fn save(canvas: &Canvas, path: &Path) -> Result<(), CanvasError> {
    check_finite(canvas)?;
    let document = DocumentRef {
        format: FORMAT_VERSION,
        items: &canvas.items,
    };
    let bytes = serde_json::to_vec(&document)?;
    write_atomic(path, &bytes)
}

/// Refuse a canvas with a number that JSON would write as `null`.
///
/// `serde_json` writes NaN and the infinities as `null` and still reports
/// success, which would make a file that `load` refuses. Check before the
/// temp file exists, so nothing is written.
fn check_finite(canvas: &Canvas) -> Result<(), CanvasError> {
    for (index, item) in canvas.items.iter().enumerate() {
        let transform = &item.transform;
        let mut values = vec![
            transform.pos[0],
            transform.pos[1],
            transform.size[0],
            transform.size[1],
            transform.rotation,
        ];
        if let Some(crop) = &transform.crop {
            values.extend([crop.x, crop.y, crop.width, crop.height]);
        }
        match &item.kind {
            ItemKind::Stroke { width, points, .. } => {
                values.push(*width);
                values.extend(points.iter().flatten().copied());
            }
            ItemKind::Arrow {
                width, from, to, ..
            }
            | ItemKind::Line {
                width, from, to, ..
            } => {
                values.push(*width);
                values.extend([from[0], from[1], to[0], to[1]]);
            }
            ItemKind::Rect { width, .. } => values.push(*width),
            ItemKind::Image { .. } | ItemKind::Text { .. } | ItemKind::Sticky { .. } => {}
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err(CanvasError::NonFinite { index });
        }
    }
    Ok(())
}

/// The prefix of the temp files a save writes beside a canvas.
pub const TEMP_PREFIX: &str = ".tcanvas-tmp-";

/// The temp path a save writes beside `path`.
///
/// The name is short and fixed in shape, keeps inside `NAME_MAX` for any final
/// name, and carries the process id, so two processes never share one.
#[must_use]
pub fn temp_path(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    parent.join(format!("{TEMP_PREFIX}{}-{seq}", std::process::id()))
}

/// Whether `name` is a temp name [`temp_path`] writes.
#[must_use]
pub fn is_temp_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(TEMP_PREFIX) else {
        return false;
    };
    let Some((pid, seq)) = rest.split_once('-') else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    digits(pid) && digits(seq)
}

/// Write `bytes` at `path` through a temp file in the same folder.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CanvasError> {
    let temp = temp_path(path);

    if let Err(source) = std::fs::write(&temp, bytes) {
        let _ = std::fs::remove_file(&temp);
        return Err(CanvasError::Io {
            path: path.to_path_buf(),
            source,
        });
    }
    if let Err(source) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(CanvasError::Io {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests;
