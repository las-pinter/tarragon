//! Filter engine: compose the active filters into one thumbnail query.
//!
//! The semantics are tags AND, colors AND, folders OR, and a file name
//! substring that ignores case, Unicode included, and never looks at folder
//! names. The gallery's search box matches the same way. A folder matches all of its descendants: its direct children and
//! the files in any subfolder. Browsing one folder is different and lists
//! direct children only.
//! The filename text is used as-is, so a whitespace-only text is a real
//! filter. The result comes back in natural full-path order.
//! The query runs on the shared connection. The caller chooses the folder
//! scope, so a folder scope passes only the current folder in `folders`.

use std::path::Path;

use rusqlite::types::Value;
use tarragon_core::color::TRANSPARENT_TAG;
use tarragon_core::filter_state::FilterState;
use tarragon_core::sorting::natural_path_cmp;

use crate::like::folder_range;
use crate::repository::{THUMBNAIL_COLUMNS, Thumbnail, row_to_thumbnail};
use crate::{Database, DbError};

/// Push an "every one of these tag names is present" condition.
///
/// The `HAVING COUNT` clause gives AND semantics: a path must carry all
/// names, not just one. The names come from the user tags, or from the
/// color buckets plus the `transparent` tag.
fn push_name_group(conditions: &mut Vec<String>, params: &mut Vec<Value>, names: &[&str]) {
    let placeholders = vec!["?"; names.len()].join(", ");
    conditions.push(format!(
        "path IN (SELECT ft.path FROM file_tags ft JOIN tags t ON t.id = ft.tag_id \
         WHERE t.name IN ({placeholders}) GROUP BY ft.path \
         HAVING COUNT(DISTINCT t.name) = ?)"
    ));
    for name in names {
        params.push(Value::Text((*name).to_owned()));
    }
    params.push(Value::Integer(
        i64::try_from(names.len()).unwrap_or(i64::MAX),
    ));
}

/// The file name text of a filter, lower-cased once.
///
/// SQLite `LIKE` folds ASCII only and sees the whole path, so the text is
/// matched here, after the query, against the last path part.
struct Needle(Option<String>);

impl Needle {
    fn new(text: &str) -> Self {
        Self((!text.is_empty()).then(|| text.to_lowercase()))
    }

    /// Whether the file name of the stored `path` holds the text. A stored
    /// path always uses `/`.
    fn matches(&self, path: &str) -> bool {
        let Some(needle) = &self.0 else {
            return true;
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        name.to_lowercase().contains(needle.as_str())
    }
}

/// Build the filtered SELECT of `columns` and its bound values.
///
/// The conditions join with AND. The folder terms join with OR inside one
/// condition. A whitespace-only text is not empty, so it adds one condition
/// and is not trimmed.
fn filter_sql(columns: &str, filters: &FilterState) -> (String, Vec<Value>) {
    let mut conditions: Vec<String> = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if !filters.folders.is_empty() {
        let mut terms: Vec<String> = Vec::new();
        for folder in &filters.folders {
            terms.push("(path >= ? AND path < ?)".to_owned());
            let name = folder.to_string_lossy();
            let (low, high) = folder_range(&name);
            params.push(Value::Text(low));
            params.push(Value::Text(high));
        }
        let mut group = String::from("(");
        group.push_str(&terms.join(" OR "));
        group.push(')');
        conditions.push(group);
    }

    if !filters.tags.is_empty() {
        let names: Vec<&str> = filters.tags.iter().map(String::as_str).collect();
        push_name_group(&mut conditions, &mut params, &names);
    }

    if !filters.colors.is_empty() || filters.transparent {
        let mut names: Vec<&str> = filters
            .colors
            .iter()
            .map(|bucket| bucket.as_str())
            .collect();
        if filters.transparent {
            names.push(TRANSPARENT_TAG);
        }
        names.sort_unstable();
        push_name_group(&mut conditions, &mut params, &names);
    }

    let mut sql = format!("SELECT {columns} FROM thumbnails");
    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conditions.join(" AND "));
    }
    sql.push_str(" ORDER BY path");
    (sql, params)
}

impl Database {
    /// Return the thumbnail rows that match every active filter.
    ///
    /// Folders combine with OR and each matches all descendants. Tags and
    /// colors each require every selected name. The `transparent` tag joins
    /// the color group. The text is a substring of the file name, matched
    /// without case and with no trim; folder names never match it. Rows
    /// come back in natural full-path order.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn filter_thumbnails(&self, filters: &FilterState) -> Result<Vec<Thumbnail>, DbError> {
        let (sql, params) = filter_sql(THUMBNAIL_COLUMNS, filters);
        let conn = self.lock()?;
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params), row_to_thumbnail)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        let text = Needle::new(&filters.text);
        out.retain(|row| text.matches(&row.path));
        out.sort_by(|left, right| natural_path_cmp(Path::new(&left.path), Path::new(&right.path)));
        Ok(out)
    }

    /// Return the stored paths of the rows that match every active filter.
    ///
    /// The filters work as in [`Database::filter_thumbnails`], but only the
    /// path column is read and the paths come back in no set order.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Sqlite`] when the read fails. Returns
    /// [`DbError::LockPoisoned`] after a panic poisoned the lock.
    pub fn filter_paths(&self, filters: &FilterState) -> Result<Vec<String>, DbError> {
        let (sql, params) = filter_sql("path", filters);
        let conn = self.lock()?;
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(params), |row| row.get(0))?;
        let mut out: Vec<String> = rows.collect::<Result<_, _>>()?;
        let text = Needle::new(&filters.text);
        out.retain(|path| text.matches(path));
        Ok(out)
    }
}
