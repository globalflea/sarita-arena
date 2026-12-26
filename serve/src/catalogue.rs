// Copyright (c) 2026 the Sarita project authors

//! `/catalogue`: the messages of an OpenAPI file or of a described protocol under the root, with their fields
//! (`sarita_arena::contract::Catalogue` makes it; the command line prints the same). A file that a specification
//! or a description refers to is read only under the root, through [`Root::resolve`]; a URL is never fetched.

use std::path::Path;

use sarita_arena::contract::{Catalogue, CatalogueError, MAX_CATALOGUE_BYTES, Protocol};
use sarita_arena_wire::{Failure, limits, load_with};
use serde_json::Value as Json;

use crate::error::{ApiError, ErrorKind};
use crate::files::read_text;
use crate::query::Query;
use crate::root::{Resolved, Root};
use crate::sources;

/// The folder under the root whose folders are protocol packs.
pub(crate) const PACKS: &str = "Protocols";
/// The file that makes a folder a pack.
pub(crate) const DESCRIPTION: &str = "protocol.awire";

/// The catalogue of `path=` or `protocol=`, narrowed by `filter=`.
///
/// # Errors
/// `bad_request` without one of the two, or with both; the path's refusals; `too_large`; `not_found` for a protocol that
/// no pack has; `invalid` for a file that is no OpenAPI 3.0 or 3.1 document or does not parse, a description with
/// mistakes, and a name that two packs have.
pub(crate) fn answer(root: &Root, query: &Query) -> Result<Json, ApiError> {
    let filter = query.non_empty("filter");
    let given = (query.non_empty("path"), query.non_empty("protocol"));
    let catalogue = match given {
        (Some(path), None) => specification(root, &path, filter.as_deref())?,
        (None, Some(name)) => Catalogue::described(&protocol(root, &name)?, filter.as_deref()),
        _ => {
            return Err(ApiError::new(
                ErrorKind::BadRequest,
                "give either 'path' (an OpenAPI file) or 'protocol' (the name of a described protocol)",
            ));
        }
    };
    Ok(catalogue.to_json())
}

fn specification(root: &Root, path: &str, filter: Option<&str>) -> Result<Catalogue, ApiError> {
    let found = root.resolve(path)?;
    let limit = u64::try_from(MAX_CATALOGUE_BYTES).unwrap_or(u64::MAX);
    let (text, _) = read_text(&found, limit)?;
    let folder = found.relative.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut files = |file: &str| {
        let beside = beside(root, folder, file).map_err(|error| error.message)?;
        let text = read_text(&beside, limit).map_err(|error| error.message)?;
        Ok(text.0)
    };
    let catalogue = Catalogue::open_api(&found.relative, &text, filter, &mut files);
    catalogue.map_err(|error| {
        let message = error.to_string();
        match error {
            CatalogueError::TooLarge { .. } => ApiError::new(ErrorKind::TooLarge, message),
            CatalogueError::Unreadable {
                place: Some((line, column)),
                ..
            } => ApiError::new(ErrorKind::Invalid, message)
                .at(format!("{}:{line}:{column}", found.relative)),
            _ => ApiError::new(ErrorKind::Invalid, message),
        }
    })
}

/// The file that `written` names from `folder` (both `/`-separated, `folder` relative to the root). Unlike a path in a
/// request it may have `..`, taken out by its text, as long as it stays inside.
///
/// # Errors
/// `forbidden` for an absolute path and for one that leaves the root, by its text or through a symlink; `not_found`.
fn beside(root: &Root, folder: &str, written: &str) -> Result<Resolved, ApiError> {
    let outside = || {
        ApiError::new(
            ErrorKind::Forbidden,
            format!("'{written}' is refused: it leads outside the root"),
        )
    };
    if written.starts_with('/') {
        return Err(outside());
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(written.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(outside)?;
            }
            name => parts.push(name),
        }
    }
    root.resolve(&parts.join("/"))
}

/// Reads and checks the description at `path` (relative to the root) and its imports, all under the root.
pub(crate) fn description(root: &Root, path: &str) -> Result<Protocol, Failure> {
    let limit = u64::try_from(limits::FILE_BYTES).unwrap_or(u64::MAX);
    load_with(Path::new(path), &mut |file: &Path| {
        let name = file.to_str().ok_or("a path must be UTF-8")?;
        let found = beside(root, "", name).map_err(|error| error.message)?;
        let text = read_text(&found, limit).map_err(|error| error.message)?;
        Ok(text.0)
    })
}

/// The protocol called `name` among the packs under the root.
fn protocol(root: &Root, name: &str) -> Result<Protocol, ApiError> {
    let (packs, _) = sources::packs(root);
    let known: Vec<&str> = packs.iter().map(|pack| pack.name.as_str()).collect();
    let known = if known.is_empty() {
        "none".to_owned()
    } else {
        known.join(", ")
    };
    let mut named = packs.into_iter().filter(|pack| pack.name == name);
    let Some(pack) = named.next() else {
        return Err(ApiError::new(
            ErrorKind::NotFound,
            format!("no protocol pack in {PACKS}/ is called '{name}' (known: {known})"),
        ));
    };
    if let Some(other) = named.next() {
        return Err(ApiError::new(
            ErrorKind::Invalid,
            format!(
                "two protocol packs are called '{name}': {} and {}",
                pack.path, other.path
            ),
        ));
    }
    pack.checked.map_err(|failure| {
        let error = ApiError::new(ErrorKind::Invalid, failure.to_string());
        match failure.errors().first() {
            Some(first) => error.at(sources::location(first)),
            None => error,
        }
    })
}
