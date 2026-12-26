// Copyright (c) 2026 the Sarita project authors

//! `/files`, `/file` and `/report`: listing one folder, reading one text file, reading one report. Synchronous (the
//! handlers run them on Tokio's blocking pool).

use std::fs::{File, Metadata};
use std::io::Read;
use std::time::UNIX_EPOCH;

use serde_json::{Value as Json, json};

use crate::error::{ApiError, ErrorKind};
use crate::kind::{self, FileKind};
use crate::root::{Resolved, Root};

/// The most entries `/files` answers for one folder (then `truncated` is true).
pub(crate) const MAX_ENTRIES: usize = 2000;
/// The largest file `/file` and `/report` read.
pub(crate) const MAX_TEXT: u64 = 2 * 1024 * 1024;
/// Folder names never listed (besides hidden entries, whose names start with `.`, such as `.git`).
pub(crate) const SKIPPED: [&str; 2] = ["target", "node_modules"];

/// The entries of the folder `dir` (relative to the root), sorted by name, not recursive.
///
/// # Errors
/// The path's refusals; `bad_request` when it is a file; `not_found` when it cannot be read.
pub(crate) fn list(root: &Root, dir: &str) -> Result<Json, ApiError> {
    let folder = root.resolve(dir)?;
    if !folder.real.is_dir() {
        return Err(ApiError::new(
            ErrorKind::BadRequest,
            format!("'{}' is not a folder", folder.relative),
        ));
    }
    let reading = std::fs::read_dir(&folder.real).map_err(|e| {
        ApiError::new(
            ErrorKind::NotFound,
            format!("'{}' cannot be read: {e}", folder.relative),
        )
    })?;
    let mut names: Vec<String> = reading
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && !SKIPPED.contains(&name.as_str()))
        .collect();
    names.sort();
    let mut entries = Vec::new();
    let mut truncated = false;
    for name in names {
        let path = folder.real.join(&name);
        // A symlink is listed only when it leads somewhere inside the root.
        let is_link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        if is_link && !root.contains(&path) {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if entries.len() == MAX_ENTRIES {
            truncated = true;
            break;
        }
        let relative = if folder.relative.is_empty() {
            name.clone()
        } else {
            format!("{}/{name}", folder.relative)
        };
        let kind = kind::detect(&path, &metadata);
        entries.push(json!({
            "name": name,
            "path": relative,
            "kind": kind.as_str(),
            "size": (kind != FileKind::Folder).then_some(metadata.len()),
            "modified": modified_millis(&metadata),
        }));
    }
    Ok(json!({ "dir": folder.relative, "entries": entries, "truncated": truncated }))
}

/// `{ path, kind, size, text }` of a text file.
///
/// # Errors
/// The path's refusals; `bad_request` for a folder; `too_large` over [`MAX_TEXT`]; `unsupported` when not UTF-8.
pub(crate) fn file(root: &Root, path: &str) -> Result<Json, ApiError> {
    let found = root.resolve(path)?;
    let (text, metadata) = read_text(&found, MAX_TEXT)?;
    let kind = kind::detect(&found.real, &metadata);
    Ok(
        json!({ "path": found.relative, "kind": kind.as_str(), "size": metadata.len(), "text": text }),
    )
}

/// A report's text exactly as it is on disk, once checked to be a report.
///
/// # Errors
/// As [`file`]; `invalid` when the text is not JSON (with its location) or lacks a report's top-level keys.
pub(crate) fn report(root: &Root, path: &str) -> Result<String, ApiError> {
    let found = root.resolve(path)?;
    let (text, _) = read_text(&found, MAX_TEXT)?;
    let json: Json = serde_json::from_str(&text).map_err(|e| {
        ApiError::new(
            ErrorKind::Invalid,
            format!("'{}' is not JSON: {e}", found.relative),
        )
        .at(format!("{}:{}:{}", found.relative, e.line(), e.column()))
    })?;
    if !kind::is_report(&json) {
        return Err(ApiError::new(
            ErrorKind::Invalid,
            format!(
                "'{}' is not a report (it lacks scenario, status, totalEvents or failures)",
                found.relative
            ),
        ));
    }
    Ok(text)
}

/// The UTF-8 text of a resolved file of at most `limit` bytes, and its metadata.
///
/// # Errors
/// `bad_request` for a folder; `too_large` over `limit` (checked before reading and while reading, so a file that
/// grows is still bounded); `unsupported` when not UTF-8; `not_found` when it cannot be read.
pub(crate) fn read_text(found: &Resolved, limit: u64) -> Result<(String, Metadata), ApiError> {
    let unreadable = |e: std::io::Error| {
        ApiError::new(
            ErrorKind::NotFound,
            format!("'{}' cannot be read: {e}", found.relative),
        )
    };
    let metadata = std::fs::metadata(&found.real).map_err(unreadable)?;
    if metadata.is_dir() {
        return Err(ApiError::new(
            ErrorKind::BadRequest,
            format!("'{}' is a folder, not a file", found.relative),
        ));
    }
    let too_large = || {
        ApiError::new(
            ErrorKind::TooLarge,
            format!("'{}' is larger than {limit} bytes", found.relative),
        )
    };
    if metadata.len() > limit {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    File::open(&found.real)
        .and_then(|file| file.take(limit.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(unreadable)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(too_large());
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        ApiError::new(
            ErrorKind::Unsupported,
            format!("'{}' is not UTF-8 text", found.relative),
        )
    })?;
    Ok((text, metadata))
}

fn modified_millis(metadata: &Metadata) -> Option<u64> {
    let since = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}
