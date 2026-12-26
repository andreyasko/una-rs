//! Reading UNA rows whatever MariaDB integer width or text type a column
//! has: UNA's schema varies between versions and modules.

use sqlx::Row;
use sqlx::mysql::MySqlRow;

pub(crate) fn int(row: &MySqlRow, column: &str) -> i64 {
    if let Ok(v) = row.try_get::<i64, _>(column) {
        return v;
    }
    if let Ok(v) = row.try_get::<i32, _>(column) {
        return i64::from(v);
    }
    if let Ok(v) = row.try_get::<u32, _>(column) {
        return i64::from(v);
    }
    if let Ok(v) = row.try_get::<u64, _>(column) {
        return i64::try_from(v).unwrap_or(i64::MAX);
    }
    if let Ok(v) = row.try_get::<i16, _>(column) {
        return i64::from(v);
    }
    if let Ok(v) = row.try_get::<i8, _>(column) {
        return i64::from(v);
    }
    if let Ok(v) = row.try_get::<u8, _>(column) {
        return i64::from(v);
    }
    if let Ok(Some(v)) = row.try_get::<Option<i64>, _>(column) {
        return v;
    }
    0
}

pub(crate) fn text(row: &MySqlRow, column: &str) -> String {
    if let Ok(Some(v)) = row.try_get::<Option<String>, _>(column) {
        return v;
    }
    if let Ok(Some(v)) = row.try_get::<Option<Vec<u8>>, _>(column) {
        return String::from_utf8_lossy(&v).into_owned();
    }
    String::new()
}

/// A UNA timestamp column as a time, or `None` when it's 0.
pub(crate) fn time(secs: i64) -> Option<chrono::DateTime<chrono::Utc>> {
    if secs <= 0 {
        None
    } else {
        chrono::DateTime::from_timestamp(secs, 0)
    }
}

/// `chars` characters of `s` at most.
pub(crate) fn clip(s: &str, chars: usize) -> String {
    s.chars().take(chars).collect()
}

/// Whether a source query failed because the table doesn't exist: the
/// site doesn't have that module.
pub(crate) fn missing_table(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(db) if db.code().as_deref() == Some("42S02"))
}

/// The rows of a module's table, none when the site doesn't have the module.
/// Not for a table every site has: without it, something else is wrong.
pub(crate) fn rows_if_installed(rows: sqlx::Result<Vec<MySqlRow>>) -> sqlx::Result<Vec<MySqlRow>> {
    match rows {
        Err(e) if missing_table(&e) => Ok(Vec::new()),
        rows => rows,
    }
}

/// Whether a source query failed because a table or a column of it doesn't
/// exist: the site doesn't have that module, or has an older one.
pub(crate) fn missing(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(db) if matches!(db.code().as_deref(), Some("42S02" | "42S22")))
}
