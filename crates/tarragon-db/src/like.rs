//! Path helpers shared by the repository and the filter engine.
//!
//! Folder matches use [`folder_range`], which is case-sensitive and needs no
//! `LIKE` pattern. The file name text search runs in Rust, not in SQL.

/// Return the database key form of `path`: on Windows backslashes become
/// forward slashes, elsewhere the text stays as it is.
pub(crate) fn normalize_path(path: &str) -> String {
    tarragon_core::path_key::normalize_key(path)
}

/// Return the half-open range `[low, high)` that holds every descendant of a
/// folder.
///
/// The compare is the BINARY collation, so it is bytewise and case-sensitive.
/// The char `0` follows `/` in ASCII. A path in the range therefore starts
/// with the folder and a `/`, and a sibling such as `Pics2` falls outside.
/// The bounds are plain values and need no LIKE escape.
pub(crate) fn folder_range(folder: &str) -> (String, String) {
    let normalized = normalize_path(folder);
    let prefix = normalized.trim_end_matches('/');
    (format!("{prefix}/"), format!("{prefix}0"))
}
