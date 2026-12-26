// Copyright (c) 2026 the Sarita project authors

//! Paths into values: `a.b[0].c`.

use std::fmt;

use super::{Object, Value};

/// One step of a path: an object key or an array index.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PathSegment {
    /// The field with this name.
    Key(String),
    /// The element at this position (0-based).
    Index(u64),
}

impl fmt::Display for PathSegment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathSegment::Key(key) => write!(f, ".{key}"),
            PathSegment::Index(index) => write!(f, "[{index}]"),
        }
    }
}

/// Splits `a.b[0].c` into segments the way the Swift version does: parts separated by `.`, each a key optionally
/// followed by `[n]` indexes. Returns `None` for a malformed path: an empty part (`a..b`, `a.`), text after a `]`
/// that is not another `[n]`, an index that is not a whole number, or a negative index (which can never match).
pub fn parse_path(path: &str) -> Option<Vec<PathSegment>> {
    let mut segments = Vec::new();
    for part in path.split('.') {
        let Some(open) = part.find('[') else {
            if part.is_empty() {
                return None;
            }
            segments.push(PathSegment::Key(part.to_owned()));
            continue;
        };
        let (name, mut rest) = part.split_at(open);
        if !name.is_empty() {
            segments.push(PathSegment::Key(name.to_owned()));
        }
        while !rest.is_empty() {
            let inner = rest.strip_prefix('[')?;
            let close = inner.find(']')?;
            let (number, after) = inner.split_at(close);
            segments.push(PathSegment::Index(parse_index(number)?));
            rest = after.get(1..)?;
        }
    }
    (!segments.is_empty()).then_some(segments)
}

/// An index as Swift's `Int(text)` reads it (an optional sign, decimal digits, within `i64`), refusing negatives.
fn parse_index(text: &str) -> Option<u64> {
    text.parse::<i64>().ok().and_then(|i| u64::try_from(i).ok())
}

/// Follows `segments` from `root`: keys into objects, indexes into arrays. `None` when a step finds nothing.
pub(crate) fn follow<'v>(root: &'v Value, segments: &[PathSegment]) -> Option<&'v Value> {
    segments
        .iter()
        .try_fold(root, |current, segment| match segment {
            PathSegment::Key(key) => current.get(key),
            PathSegment::Index(index) => current.at(*index),
        })
}

/// Reads `path` (text such as `coordinates.lat` or `items[0].id`) from the top-level `fields`. The first segment
/// must be a key. `None` for a malformed path or a missing value.
pub fn lookup_path<'v>(fields: &'v Object, path: &str) -> Option<&'v Value> {
    let segments = parse_path(path)?;
    let (first, rest) = segments.split_first()?;
    let PathSegment::Key(first) = first else {
        return None;
    };
    follow(fields.get(first)?, rest)
}
