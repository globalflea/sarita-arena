// Copyright (c) 2026 the Sarita project authors

//! The scenario files of a suite (Swift `SuiteFiles`): patterns expand in the order written, the matches of one
//! pattern sorted; files holding a `suite` or an `environment` are skipped by patterns. A plain path that does not
//! exist, or a pattern that matches nothing, is an error.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use sarita_arena::lang::token::TokenKind;
use sarita_arena::lang::tokenize;

use super::SuiteError;
use crate::env::normalized;

/// Folders deeper than this are not searched; links to folders are never followed.
const MAX_DEPTH: usize = 64;

/// Expands `patterns` against `base`.
pub fn expand(patterns: &[String], base: &Path) -> Result<Vec<PathBuf>, SuiteError> {
    let mut files = Vec::new();
    let mut all: Option<Vec<String>> = None;
    for pattern in patterns {
        if !pattern.contains(['*', '?']) {
            let path = if pattern.starts_with('/') {
                PathBuf::from(pattern)
            } else {
                base.join(pattern)
            };
            if !path.exists() {
                return Err(SuiteError::Missing(pattern.clone()));
            }
            files.push(normalized(&path));
            continue;
        }
        let regex = Regex::new(&format!("^{}$", regex_body(pattern)))
            .map_err(|_| SuiteError::NoMatch(pattern.clone()))?;
        let candidates = all.get_or_insert_with(|| arena_files(base));
        let mut matches: Vec<&String> = candidates.iter().filter(|r| regex.is_match(r)).collect();
        matches.sort();
        let scenarios: Vec<PathBuf> = matches
            .into_iter()
            .map(|relative| normalized(&base.join(relative)))
            .filter(|path| is_scenario(path))
            .collect();
        if scenarios.is_empty() {
            return Err(SuiteError::NoMatch(pattern.clone()));
        }
        files.extend(scenarios);
    }
    Ok(files)
}

/// `**/` any folders, `**` anything, `*` within one name, `?` one character.
pub fn regex_body(pattern: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**/") {
            out.push_str("(?:.*/)?");
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix("**") {
            out.push_str(".*");
            rest = after;
            continue;
        }
        match c {
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            other => out.push_str(&regex::escape(&other.to_string())),
        }
        rest = rest.get(c.len_utf8()..).unwrap_or_default();
    }
    out
}

/// `.arena` files under `base`, relative to it (`.build/` left out).
fn arena_files(base: &Path) -> Vec<String> {
    let mut found = Vec::new();
    walk(base, Path::new(""), 0, &mut found);
    found
        .into_iter()
        .filter(|p| p.ends_with(".arena") && !p.starts_with(".build/"))
        .collect()
}

fn walk(base: &Path, at: &Path, depth: usize, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(base.join(at)) else {
        return;
    };
    for entry in entries.flatten() {
        let path = at.join(entry.file_name());
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() && depth < MAX_DEPTH {
            walk(base, &path, depth.saturating_add(1), found);
        } else if kind.is_file() || (kind.is_symlink() && base.join(&path).is_file()) {
            found.push(path.to_string_lossy().into_owned());
        }
    }
}

/// A file that cannot be read or lexed counts as a scenario, so loading it reports the error.
fn is_scenario(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    match tokenize(&text, &path.display().to_string()) {
        Ok(tokens) => !matches!(
            tokens.first().map(|t| &t.kind),
            Some(TokenKind::Identifier(word)) if word == "suite" || word == "environment"
        ),
        Err(_) => true,
    }
}
