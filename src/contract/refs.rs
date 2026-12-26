// Copyright (c) 2026 the Sarita project authors

//! `$ref` resolution (Swift `RefResolver`): local (`#/components/schemas/Order`) and files
//! (`common.yaml#/Order`). As in Swift, every reference resolves against the root document and its folder, also a
//! reference written inside a referenced file (kept for compatibility: resolving against the holding file
//! changes the outcome of multi-file contracts; the fix is to pass the target's document down in `expand`). A
//! reference that cannot be resolved, or one that leads back to itself, stays `{ "$ref": "…" }` (Ajv resolves
//! local ones later).
//!
//! Bounded: at most 32 references are followed in a chain, expansion stops 256 levels deep, and the expanded
//! values of one contract are counted, so a document built to blow up (references fanning out at every level) is
//! an error instead of an exhausted machine. A referenced file that cannot be read is an error naming the
//! reference (Swift left it unresolved without a word); a URL is not a file and stays unresolved.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use super::error::ContractError;
use super::spec::load_spec;
use crate::value::Value;

/// References followed in one chain (Swift's bound).
const MAX_CHAIN: usize = 32;
/// Nesting below which references are no longer expanded.
const MAX_NESTING: usize = 256;
/// Values one contract's expansions may produce.
pub const MAX_EXPANDED_VALUES: usize = 500_000;

/// The documents of one contract and the state of its expansion.
pub(crate) struct RefResolver {
    /// Document key (an absolute path, or `""` for a document read from text) → document.
    documents: BTreeMap<String, Value>,
    root: String,
    name: String,
    remaining: usize,
    error: Option<ContractError>,
}

impl RefResolver {
    /// The resolver of `root`, read from `path` (`None`: from text, so file references stay unresolved).
    pub(crate) fn new(root: Value, path: Option<&Path>, name: &str) -> RefResolver {
        let key = path.map(normalized).unwrap_or_default();
        RefResolver {
            documents: BTreeMap::from([(key.clone(), root)]),
            root: key,
            name: name.to_owned(),
            remaining: MAX_EXPANDED_VALUES,
            error: None,
        }
    }

    /// The first error met (an unreadable referenced file, too many values).
    pub(crate) fn take_error(&mut self) -> Option<ContractError> {
        self.error.take()
    }

    /// `value` (a part of the root document) with every `$ref` inside it replaced by its target.
    pub(crate) fn resolve(&mut self, value: Option<&Value>) -> Option<Value> {
        let root = self.root.clone();
        value.map(|v| self.expand(v, &root, 0, 0, &mut Vec::new()))
    }

    fn expand(
        &mut self,
        value: &Value,
        document: &str,
        chain: usize,
        nesting: usize,
        seen: &mut Vec<String>,
    ) -> Value {
        if self.remaining == 0 {
            return Value::Null;
        }
        self.remaining = self.remaining.saturating_sub(1);
        if self.remaining == 0 && self.error.is_none() {
            self.error = Some(ContractError::TooLarge {
                file: self.name.clone(),
                limit: MAX_EXPANDED_VALUES,
            });
        }
        let next = nesting.saturating_add(1);
        match value {
            Value::Object(fields) => {
                if let Some(Value::String(reference)) = fields.get("$ref") {
                    // Resolved, or kept as written (siblings included), as Swift does.
                    if chain < MAX_CHAIN
                        && nesting < MAX_NESTING
                        && let Some((key, target)) = self.lookup(reference, document)
                        && !seen.contains(&key)
                    {
                        seen.push(key);
                        // The target's own references also resolve against `document`, the
                        // root.
                        let out =
                            self.expand(&target, document, chain.saturating_add(1), next, seen);
                        seen.pop();
                        return out;
                    }
                    return value.clone();
                }
                if nesting >= MAX_NESTING {
                    return value.clone();
                }
                Value::Object(
                    fields
                        .iter()
                        .map(|(k, v)| (k.clone(), self.expand(v, document, chain, next, seen)))
                        .collect(),
                )
            }
            Value::Array(items) if nesting < MAX_NESTING => Value::Array(
                items
                    .iter()
                    .map(|v| self.expand(v, document, chain, next, seen))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// The target of `reference` resolved against `document`: its identity (document#pointer) and value.
    fn lookup(&mut self, reference: &str, document: &str) -> Option<(String, Value)> {
        let (file, pointer) = match reference.split_once('#') {
            Some((file, pointer)) => (file, Some(pointer)),
            None => (reference, None),
        };
        let target = if file.is_empty() {
            document.to_owned()
        } else {
            self.file(file, reference, document)?
        };
        let mut current = self.documents.get(&target)?;
        for token in pointer.unwrap_or("").split('/').filter(|t| !t.is_empty()) {
            let key = token.replace("~1", "/").replace("~0", "~");
            current = match current {
                Value::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i))?,
                Value::Object(fields) => fields.get(&key)?,
                _ => return None,
            };
        }
        Some((
            format!("{target}#{}", pointer.unwrap_or("")),
            current.clone(),
        ))
    }

    /// The key of file `file`, relative to `document`'s folder, loaded on first use.
    fn file(&mut self, file: &str, reference: &str, document: &str) -> Option<String> {
        if file.contains("://") || document.is_empty() {
            return None;
        }
        let folder = Path::new(document).parent().unwrap_or(Path::new("/"));
        let key = normalized(&folder.join(file));
        if !self.documents.contains_key(&key) {
            match load_spec(Path::new(&key)) {
                Ok(loaded) => {
                    self.documents.insert(key.clone(), loaded);
                }
                Err(error) => {
                    if self.error.is_none() {
                        self.error = Some(ContractError::Reference {
                            file: document.to_owned(),
                            reference: reference.to_owned(),
                            why: error.to_string(),
                        });
                    }
                    return None;
                }
            }
        }
        Some(key)
    }
}

/// `path` made absolute with `.` and `..` resolved lexically.
fn normalized(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().into_owned()
}
