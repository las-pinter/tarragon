//! Cache upkeep that needs both the cache files and the database.
//!
//! The cache crate works in bytes and cannot reach the database, so the size
//! cap is applied here.

use std::collections::HashMap;
use std::path::Path;

use tarragon_cache::CacheError;
use tarragon_cache::store::{CacheEntry, CacheStore, TierFormat};
use tarragon_db::{Database, DbError};

/// The bytes in one GiB (2^30). The cache cap setting counts in GiB.
const BYTES_PER_GIB: u64 = 1 << 30;

/// What one eviction pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evicted {
    /// The `thumbnails` rows whose cache links were cleared.
    pub rows: usize,
    /// The total cache size in bytes after the pass.
    pub remaining_bytes: u64,
}

/// Why an eviction pass failed.
#[derive(Debug, thiserror::Error)]
pub enum MaintenanceError {
    /// A database call failed.
    #[error(transparent)]
    Db(#[from] DbError),
    /// A cache call failed.
    #[error(transparent)]
    Cache(#[from] CacheError),
}

/// Convert the cap setting from GiB (2^30 bytes) to bytes.
///
/// A negative value gives zero, which turns the cap off.
fn cap_to_bytes(cap_gb: i64) -> u64 {
    u64::try_from(cap_gb)
        .unwrap_or(0)
        .saturating_mul(BYTES_PER_GIB)
}

/// The upkeep at start: delete the temp files that a crashed write left, then
/// [`evict`].
///
/// The temp files go first, because the size total counts them. A failed
/// sweep is logged and does not stop the eviction.
///
/// # Errors
///
/// Returns the errors of [`evict`].
pub fn upkeep_at_start(
    db: &Database,
    cache: &CacheStore,
    cap_gb: i64,
) -> Result<Evicted, MaintenanceError> {
    match cache.sweep_orphan_temps() {
        Ok(0) => {}
        Ok(removed) => tracing::info!("removed {removed} leftover cache temp files"),
        Err(error) => tracing::warn!("cannot remove the leftover cache temp files: {error}"),
    }
    evict(db, cache, cap_gb)
}

/// Evict the least recently used sources until the cache fits `cap_gb` GiB.
///
/// A cap of zero or less turns the cap off. The tier files of each evicted
/// source are deleted and its `thumbnails` row loses its cache links. The row
/// itself stays, because the library view lists sources from it.
///
/// # Errors
///
/// Returns [`MaintenanceError`] when the row list or the cache pass fails.
pub fn evict(db: &Database, cache: &CacheStore, cap_gb: i64) -> Result<Evicted, MaintenanceError> {
    evict_bytes(db, cache, cap_to_bytes(cap_gb))
}

/// Evict the least recently used sources until the cache fits `cap_bytes`.
///
/// A row without all three cache paths owns no files, so it is skipped. A
/// failed link clear is logged and not counted, because the files are gone
/// and the render path rebuilds them for a row whose links point nowhere.
///
/// # Errors
///
/// Returns [`MaintenanceError`] when the row list or the cache pass fails.
fn evict_bytes(
    db: &Database,
    cache: &CacheStore,
    cap_bytes: u64,
) -> Result<Evicted, MaintenanceError> {
    let rows = db.thumbnails_by_last_accessed()?;
    let mut order = Vec::new();
    let mut row_of: HashMap<&Path, &str> = HashMap::new();
    for row in &rows {
        let (Some(small), Some(medium), Some(full)) = (
            &row.thumbnail_cache_path,
            &row.preview_cache_path,
            &row.full_cache_path,
        ) else {
            continue;
        };
        let entry = CacheEntry {
            format: if Path::new(small)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                TierFormat::Png
            } else {
                TierFormat::Jpeg
            },
            thumb320: small.into(),
            preview1024: medium.into(),
            full: full.into(),
        };
        row_of.insert(Path::new(small), row.path.as_str());
        order.push(entry);
    }
    let outcome = cache.evict_to_cap(cap_bytes, &order)?;
    if let Some(error) = &outcome.error {
        tracing::warn!("cannot remove every evicted cache file: {error}");
    }
    // One transaction for all rows: a large eviction would otherwise wait for
    // one commit per source before the first folder opens.
    let paths: Vec<String> = outcome
        .evicted
        .iter()
        .filter_map(|entry| row_of.get(entry.thumb320.as_path()))
        .map(|path| (*path).to_owned())
        .collect();
    let cleared = db.clear_cache_links_for(&paths).unwrap_or_else(|error| {
        tracing::warn!("cannot clear the cache links of evicted sources: {error}");
        0
    });
    if !outcome.evicted.is_empty() {
        tracing::info!(
            "evicted {} cached sources, {cleared} rows, {} bytes remain",
            outcome.evicted.len(),
            outcome.remaining_bytes
        );
    }
    Ok(Evicted {
        rows: cleared,
        remaining_bytes: outcome.remaining_bytes,
    })
}

#[cfg(test)]
mod tests;
