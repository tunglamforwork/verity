//! Column encodings shared by the repositories.

use std::path::Path;

use chrono::{DateTime, SecondsFormat, Utc};
use uuid::Uuid;

use crate::error::{StorageError, StorageResult};

/// Timestamps are stored as RFC 3339 with microseconds, which sort as text.
pub(crate) fn fmt_ts(ts: DateTime<Utc>) -> String {
    ts.to_rfc3339_opts(SecondsFormat::Micros, true)
}

pub(crate) fn parse_ts(s: &str, what: &str) -> StorageResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| StorageError::CorruptData(format!("{what} `{s}`: {e}")))
}

pub(crate) fn parse_opt_ts(s: Option<String>, what: &str) -> StorageResult<Option<DateTime<Utc>>> {
    s.map(|s| parse_ts(&s, what)).transpose()
}

pub(crate) fn parse_uuid(s: String, what: &str) -> StorageResult<Uuid> {
    Uuid::parse_str(&s).map_err(|e| StorageError::CorruptData(format!("{what} `{s}`: {e}")))
}

pub(crate) fn path_to_str(path: &Path) -> StorageResult<&str> {
    path.to_str().ok_or_else(|| {
        StorageError::CorruptData(format!("path is not valid UTF-8: {}", path.display()))
    })
}

/// Decode an enum column with its `parse` function.
pub(crate) fn parse_enum<T>(s: &str, what: &str, parse: fn(&str) -> Option<T>) -> StorageResult<T> {
    parse(s).ok_or_else(|| StorageError::CorruptData(format!("{what} `{s}`")))
}
