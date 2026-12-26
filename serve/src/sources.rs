// Copyright (c) 2026 the Sarita project authors

//! `/catalogue/sources`: what under the root has a catalogue: files that look like OpenAPI, and protocol packs.
//!
//! Files are found by a look at their start, so one that has its version further down is not found (its path can still be
//! asked for). Packs are the folders of `Protocols/` under the root and of nowhere else: the other places the command line
//! looks in (`--protocols`, `SARITA_ARENA_PROTOCOLS`, the current directory) may lie outside the root.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;

use sarita_arena::contract::Protocol;
use sarita_arena_wire::{Failure, WireError};
use serde_json::{Value as Json, json};

use crate::catalogue::{DESCRIPTION, PACKS, description};
use crate::error::ErrorKind;
use crate::files::SKIPPED;
use crate::root::Root;

/// Folders within folders that are looked in.
const MAX_DEPTH: usize = 8;
/// The most entries of folders looked at.
const MAX_LOOKED: usize = 10_000;
/// The most `.json`, `.yaml` and `.yml` files opened.
const MAX_OPENED: usize = 1000;
/// How much of each is read.
const START: u64 = 4096;
/// The most packs read.
const MAX_PACKS: usize = 100;

/// A pack: a folder with a description.
pub(crate) struct Pack {
    /// The name in the description, or the folder's when it cannot be read.
    pub(crate) name: String,
    /// The description, relative to the root.
    pub(crate) path: String,
    pub(crate) checked: Result<Protocol, Failure>,
}

/// `{ sources, truncated }`: the files by folder and name, then the packs. `truncated`: a bound was met.
pub(crate) fn list(root: &Root) -> Json {
    let (mut sources, mut truncated) = specifications(root);
    let (packs, more) = packs(root);
    truncated |= more;
    sources.extend(packs.iter().map(|pack| {
        let problems = match &pack.checked {
            Ok(_) => Vec::new(),
            Err(failure) if failure.errors().is_empty() => {
                vec![json!({ "message": failure.to_string(), "location": null })]
            }
            Err(failure) => {
                let errors = failure.errors().iter();
                let each = errors.map(|e| json!({ "message": e.message, "location": location(e) }));
                each.collect()
            }
        };
        json!({
            "kind": "protocol",
            "name": pack.name,
            "path": pack.path,
            "valid": pack.checked.is_ok(),
            "problems": problems,
        })
    }));
    json!({ "sources": sources, "truncated": truncated })
}

/// `file:line:column` of a mistake in a description.
pub(crate) fn location(error: &WireError) -> String {
    format!("{}:{}:{}", error.file, error.line, error.column)
}

/// The packs under the root, by folder name, and whether there are more.
pub(crate) fn packs(root: &Root) -> (Vec<Pack>, bool) {
    let (names, mut truncated) = names(root, PACKS, MAX_LOOKED);
    let mut packs = Vec::new();
    for folder in names {
        let path = format!("{PACKS}/{folder}/{DESCRIPTION}");
        // One that leads outside is listed with the refusal: its reading says so.
        if matches!(root.resolve(&path), Err(error) if error.kind == ErrorKind::NotFound) {
            continue;
        }
        if packs.len() == MAX_PACKS {
            truncated = true;
            break;
        }
        let checked = description(root, &path);
        let name = checked.as_ref().map_or(folder, |found| found.name.clone());
        packs.push(Pack {
            name,
            path,
            checked,
        });
    }
    (packs, truncated)
}

/// The files that look like OpenAPI (or its predecessor, `supported: false`).
fn specifications(root: &Root) -> (Vec<Json>, bool) {
    let mut found = Vec::new();
    let mut folders = VecDeque::from([(String::new(), 0)]);
    let (mut looked, mut opened, mut truncated) = (0usize, 0usize, false);
    while let Some((folder, depth)) = folders.pop_front() {
        let (names, more) = names(root, &folder, MAX_LOOKED.saturating_sub(looked));
        looked = looked.saturating_add(names.len());
        truncated |= more;
        for name in names {
            let path = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            let there = root.path().join(&path);
            let Ok(kind) = std::fs::symlink_metadata(&there).map(|m| m.file_type()) else {
                continue;
            };
            if kind.is_dir() {
                if depth < MAX_DEPTH {
                    folders.push_back((path, depth + 1));
                } else {
                    truncated = true;
                }
                continue;
            }
            let extension = there.extension().and_then(|e| e.to_str());
            // A link to a folder is not followed; one to a file must stay inside.
            if !matches!(extension, Some("json" | "yaml" | "yml"))
                || !there.is_file()
                || (kind.is_symlink() && !root.contains(&there))
            {
                continue;
            }
            if opened == MAX_OPENED {
                truncated = true;
                break;
            }
            opened += 1;
            let mut start = Vec::new();
            let read = File::open(&there).and_then(|f| f.take(START).read_to_end(&mut start));
            if read.is_ok()
                && let Some((key, version)) = version(&String::from_utf8_lossy(&start))
            {
                let known = ["3.0", "3.1"];
                let supported = key == "openapi"
                    && known.iter().any(|k| {
                        let rest = version.strip_prefix(k);
                        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
                    });
                found.push(json!({
                    "kind": "openapi",
                    "path": path,
                    "version": version,
                    "supported": supported,
                    "size": std::fs::metadata(&there).map(|m| m.len()).ok(),
                }));
            }
        }
    }
    (found, truncated)
}

/// The names in a folder under the root, sorted, without hidden ones and those never listed; at most `most`, and whether
/// there are more.
fn names(root: &Root, folder: &str, most: usize) -> (Vec<String>, bool) {
    let Ok(there) = root.resolve(folder) else {
        return (Vec::new(), false);
    };
    let Ok(entries) = std::fs::read_dir(&there.real) else {
        return (Vec::new(), false);
    };
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let names = names.filter(|name| !name.starts_with('.') && !SKIPPED.contains(&name.as_str()));
    let mut names: Vec<String> = names.take(most.saturating_add(1)).collect();
    let more = names.len() > most;
    names.sort();
    names.truncate(most);
    (names, more)
}

/// `openapi` or `swagger` and the version, when `start` has one of them as a key: in YAML at the start of a line, in JSON
/// anywhere.
fn version(start: &str) -> Option<(&'static str, String)> {
    let json = start.trim_start().starts_with('{');
    ["openapi", "swagger"].into_iter().find_map(|key| {
        let after = if json {
            start
                .split_once(&format!("\"{key}\""))
                .map(|(_, rest)| rest)
        } else {
            start.lines().find_map(|line| {
                let line = line.trim_start_matches(['"', '\'']);
                Some(line.strip_prefix(key)?.trim_start_matches(['"', '\'']))
            })
        };
        let value = after?.trim_start().strip_prefix(':')?.trim_start();
        let value = value.trim_start_matches(['"', '\'']);
        let end = value.find(|c: char| !c.is_ascii_alphanumeric() && !"._-".contains(c));
        let version = value.get(..end.unwrap_or(value.len()))?;
        version
            .starts_with(|c: char| c.is_ascii_digit())
            .then(|| (key, version.to_owned()))
    })
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn a_version_is_found_at_the_start_of_a_file() {
        let found = |text| version(text).map(|(key, version)| format!("{key} {version}"));
        for (text, expected) in [
            ("# x\nopenapi: 3.0.3\n", Some("openapi 3.0.3")),
            ("\"openapi\": '3.1.0'", Some("openapi 3.1.0")),
            (
                "{ \"info\": {}, \"openapi\" : \"3.1.0\"}",
                Some("openapi 3.1.0"),
            ),
            ("swagger: \"2.0\"", Some("swagger 2.0")),
            ("info:\n  openapi: 3.0.0", None),
            ("openapi: yes", None),
            ("openapis: 3.0.0", None),
            ("", None),
        ] {
            assert_eq!(found(text).as_deref(), expected, "{text}");
        }
    }
}
