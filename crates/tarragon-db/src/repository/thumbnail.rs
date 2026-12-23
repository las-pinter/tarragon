//! Thumbnail row reads and writes.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use tarragon_core::entity::FileInfo;
use tarragon_core::sorting::natural_cmp;

use crate::like::{folder_range, normalize_path};
use crate::{Database, DbError};

use super::{
    LibraryFile, PATH_CHUNK, THUMBNAIL_COLUMNS, Thumbnail, ThumbnailWrite, placeholders,
    row_to_thumbnail,
};

/// The upsert for one scan row. A conflict keeps the stored `mtime` and
/// `size` so a later render can detect a source change.
const SCAN_STUB_SQL: &str = "\
INSERT INTO thumbnails (path, mtime, size, width, height, cache_uuid, thumbnail_cache_path, preview_cache_path, full_cache_path, last_accessed)
VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, NULL, 0)
ON CONFLICT(path) DO UPDATE SET mtime = thumbnails.mtime, size = thumbnails.size";

/// Upsert one rendered row on a connection or an open transaction.
pub(super) fn write_thumbnail(conn: &Connection, record: &ThumbnailWrite) -> Result<(), DbError> {
    conn.prepare_cached(
        "INSERT INTO thumbnails (path, mtime, size, width, height, cache_uuid, \
         thumbnail_cache_path, preview_cache_path, full_cache_path, last_accessed) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         ON CONFLICT(path) DO UPDATE SET \
         mtime = excluded.mtime, size = excluded.size, width = excluded.width, \
         height = excluded.height, cache_uuid = excluded.cache_uuid, \
         thumbnail_cache_path = excluded.thumbnail_cache_path, \
         preview_cache_path = excluded.preview_cache_path, \
         full_cache_path = excluded.full_cache_path, \
         last_accessed = excluded.last_accessed",
    )?
    .execute(params![
        normalize_path(&record.path),
        record.mtime,
        record.size,
        record.width,
        record.height,
        record.cache_uuid,
        record.thumbnail_cache_path,
        record.preview_cache_path,
        record.full_cache_path,
        record.last_accessed,
    ])?;
    Ok(())
}

/// Set `last_accessed` on one path and return the number of rows changed.
pub(super) fn touch_path(conn: &Connection, path: &str, at: i64) -> Result<usize, DbError> {
    let changed = conn
        .prepare_cached("UPDATE thumbnails SET last_accessed = ?1 WHERE path = ?2")?
        .execute(params![at, normalize_path(path)])?;
    Ok(changed)
}

impl Database {
    /// Insert or update a full thumbnail row after a render completes.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when a statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn upsert_thumbnail(&self, record: &ThumbnailWrite) -> Result<(), DbError> {
        let conn = self.lock()?;
        write_thumbnail(&conn, record)
    }

    /// Read one thumbnail row by path.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn thumbnail(&self, path: &str) -> Result<Option<Thumbnail>, DbError> {
        let conn = self.lock()?;
        let sql = format!("SELECT {THUMBNAIL_COLUMNS} FROM thumbnails WHERE path = ?1");
        let record = conn
            .query_row(&sql, [normalize_path(path)], row_to_thumbnail)
            .optional()?;
        Ok(record)
    }

    /// List every thumbnail row in least-recently-accessed-first order.
    ///
    /// The order drives the LRU eviction. The `path` column breaks a tie
    /// between equal `last_accessed` values, so the order is stable. The
    /// caller builds the eviction list from the stored cache paths.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn thumbnails_by_last_accessed(&self) -> Result<Vec<Thumbnail>, DbError> {
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {THUMBNAIL_COLUMNS} FROM thumbnails ORDER BY last_accessed ASC, path ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], row_to_thumbnail)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// List every thumbnail row as a lean library entry, in no set order.
    ///
    /// The caller sorts. The read skips the other columns so a large
    /// library loads fast.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn library_files(&self) -> Result<Vec<LibraryFile>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT path, mtime, size, thumbnail_cache_path IS NOT NULL, width, height \
             FROM thumbnails",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LibraryFile {
                path: row.get(0)?,
                mtime: row.get(1)?,
                size: row.get(2)?,
                cached: row.get(3)?,
                width: row.get(4)?,
                height: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// List every thumbnail row under `folder`, direct children only.
    ///
    /// The folder match is a case-sensitive path range. A row is a direct
    /// child when the path has no `/` after the folder prefix. `length` and
    /// `substr` count characters, so a non-ASCII folder name is safe.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn thumbnails_for_folder(&self, folder: &str) -> Result<Vec<Thumbnail>, DbError> {
        let conn = self.lock()?;
        let (low, high) = folder_range(folder);
        let sql = format!(
            "SELECT {THUMBNAIL_COLUMNS} FROM thumbnails \
             WHERE path >= ?1 AND path < ?2 \
             AND instr(substr(path, length(?1) + 1), '/') = 0"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([low, high], row_to_thumbnail)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Count every thumbnail row.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn count_thumbnails(&self) -> Result<i64, DbError> {
        let conn = self.lock()?;
        let count = conn.query_row("SELECT COUNT(*) FROM thumbnails", [], |row| row.get(0))?;
        Ok(count)
    }

    /// List the distinct parent folders in the thumbnail table.
    ///
    /// The list is in natural order, so `a2` comes before `a10`. A path
    /// with no parent folder adds no entry.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn distinct_folders(&self) -> Result<Vec<String>, DbError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT path FROM thumbnails WHERE path != ''")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut folders = HashSet::new();
        for row in rows {
            let path = row?;
            if let Some(index) = path.rfind('/')
                && index > 0
            {
                folders.insert(path[..index].to_owned());
            }
        }
        let mut folders: Vec<String> = folders.into_iter().collect();
        folders.sort_by(|left, right| natural_cmp(left, right));
        Ok(folders)
    }

    /// Set `last_accessed` on many paths in one transaction.
    ///
    /// This is the batched LRU write. The method returns the number
    /// of rows it changed.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when a statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn touch_last_accessed(&self, paths: &[String], at: i64) -> Result<usize, DbError> {
        if paths.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut changed = 0;
        for path in paths {
            changed += touch_path(&tx, path, at)?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Delete one thumbnail row by path.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn delete_thumbnail(&self, path: &str) -> Result<usize, DbError> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "DELETE FROM thumbnails WHERE path = ?1",
            [normalize_path(path)],
        )?;
        Ok(changed)
    }

    /// Delete the thumbnail rows of `paths` in one transaction.
    ///
    /// The paths are deleted in chunks of `PATH_CHUNK`, so a long list cannot
    /// exceed the SQLite variable limit. Either every row goes or none does.
    /// The method returns the number of rows deleted and leaves the
    /// `file_tags` rows alone.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when a statement fails, and then deletes
    /// nothing. Returns [`DbError::LockPoisoned`] after a panic poisoned the
    /// lock.
    pub fn delete_thumbnails(&self, paths: &[&str]) -> Result<usize, DbError> {
        if paths.is_empty() {
            return Ok(0);
        }
        let normalized: Vec<String> = paths.iter().map(|path| normalize_path(path)).collect();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut changed = 0;
        for chunk in normalized.chunks(PATH_CHUNK) {
            let sql = format!(
                "DELETE FROM thumbnails WHERE path IN ({})",
                placeholders(chunk.len())
            );
            changed += tx.execute(&sql, rusqlite::params_from_iter(chunk))?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Delete every thumbnail row under `folder`, at any depth.
    ///
    /// The folder match is a case-sensitive path range. The method leaves
    /// the `file_tags` rows alone.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn delete_thumbnails_by_folder(&self, folder: &str) -> Result<usize, DbError> {
        let conn = self.lock()?;
        let (low, high) = folder_range(folder);
        let changed = conn.execute(
            "DELETE FROM thumbnails WHERE path >= ?1 AND path < ?2",
            [low, high],
        )?;
        Ok(changed)
    }

    /// Reset every row that holds a cache link to the scan state.
    ///
    /// The method sets `thumb_hash`, `cache_uuid`, the three cache paths to
    /// NULL and `last_accessed` to 0. The file rows stay: `path`, `mtime`,
    /// `size`, `width`, `height`, and `created_at` do not change. The method
    /// returns the number of rows that had a link.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn clear_cache_links(&self) -> Result<usize, DbError> {
        let conn = self.lock()?;
        // The WHERE clause skips rows that have no link, so a repeat call
        // reports no change.
        let changed = conn.execute(
            "UPDATE thumbnails SET thumb_hash = NULL, cache_uuid = NULL, \
             thumbnail_cache_path = NULL, preview_cache_path = NULL, \
             full_cache_path = NULL, last_accessed = 0 \
             WHERE thumb_hash IS NOT NULL OR cache_uuid IS NOT NULL \
             OR thumbnail_cache_path IS NOT NULL OR preview_cache_path IS NOT NULL \
             OR full_cache_path IS NOT NULL",
            [],
        )?;
        Ok(changed)
    }

    /// Point every cache link below `from` to the same place below `to`.
    ///
    /// Both are folder paths without a trailing separator, in the stored key
    /// form. A link outside `from` stays. The method returns the number of
    /// rows with a changed link.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn relocate_cache_links(&self, from: &str, to: &str) -> Result<usize, DbError> {
        let conn = self.lock()?;
        // `substr` compares exact text. LIKE would read `_` and `%` in a
        // folder name as wildcards.
        let changed = conn.execute(
            "UPDATE thumbnails SET \
             thumbnail_cache_path = CASE WHEN substr(thumbnail_cache_path, 1, length(?1)) = ?1 \
             THEN ?2 || substr(thumbnail_cache_path, length(?1) + 1) ELSE thumbnail_cache_path END, \
             preview_cache_path = CASE WHEN substr(preview_cache_path, 1, length(?1)) = ?1 \
             THEN ?2 || substr(preview_cache_path, length(?1) + 1) ELSE preview_cache_path END, \
             full_cache_path = CASE WHEN substr(full_cache_path, 1, length(?1)) = ?1 \
             THEN ?2 || substr(full_cache_path, length(?1) + 1) ELSE full_cache_path END \
             WHERE substr(thumbnail_cache_path, 1, length(?1)) = ?1 \
             OR substr(preview_cache_path, 1, length(?1)) = ?1 \
             OR substr(full_cache_path, 1, length(?1)) = ?1",
            [format!("{from}/"), format!("{to}/")],
        )?;
        Ok(changed)
    }

    /// Reset the cache links of the rows at `paths` to the scan state.
    ///
    /// It clears the same columns as [`Self::clear_cache_links`], in one
    /// transaction, and leaves every other row alone. A path with no row, or
    /// with no link, changes nothing. The method returns the number of rows
    /// that had a link.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when a statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn clear_cache_links_for(&self, paths: &[String]) -> Result<usize, DbError> {
        if paths.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut changed = 0;
        {
            let mut stmt = tx.prepare(
                "UPDATE thumbnails SET thumb_hash = NULL, cache_uuid = NULL, \
                 thumbnail_cache_path = NULL, preview_cache_path = NULL, \
                 full_cache_path = NULL, last_accessed = 0 \
                 WHERE path = ?1 AND (thumb_hash IS NOT NULL OR cache_uuid IS NOT NULL \
                 OR thumbnail_cache_path IS NOT NULL OR preview_cache_path IS NOT NULL \
                 OR full_cache_path IS NOT NULL)",
            )?;
            for path in paths {
                changed += stmt.execute([normalize_path(path)])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Write one folder group of scan results in a single transaction.
    ///
    /// Each file becomes a row with the scanned width and height and no
    /// cache paths. A conflict keeps the stored `mtime` and `size`. The
    /// method returns the number of files in the group.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when a statement fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn write_scan_group(&self, files: &[FileInfo]) -> Result<usize, DbError> {
        if files.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(SCAN_STUB_SQL)?;
            for file in files {
                let path = normalize_path(&file.path.to_string_lossy());
                let size = i64::try_from(file.size).unwrap_or(i64::MAX);
                stmt.execute(params![path, file.mtime, size, file.width, file.height])?;
            }
        }
        tx.commit()?;
        Ok(files.len())
    }
}
