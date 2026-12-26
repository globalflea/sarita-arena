// Copyright (c) 2026 the Sarita project authors

//! The scenario files of a folder run: every `.arena` file under the folder (sorted by relative path, `.build/`
//! left out), except files holding a `suite` or an `environment`.

use std::fs;
use std::path::{Path, PathBuf};

use sarita_arena::lang::token::TokenKind;
use sarita_arena::lang::tokenize;

/// Folders deeper than this under the base are not searched (symbolic links to folders are never followed).
const MAX_DEPTH: usize = 64;

/// The scenario files under `base`, absolute, sorted by their path relative to `base`.
pub fn scenario_files(base: &Path) -> Result<Vec<PathBuf>, String> {
    let mut relative = Vec::new();
    walk(base, Path::new(""), 0, &mut relative)
        .map_err(|e| format!("cannot read {}: {e}", base.display()))?;
    let mut relative: Vec<String> = relative
        .into_iter()
        .filter(|path| path.ends_with(".arena") && !path.starts_with(".build/"))
        .collect();
    relative.sort();
    Ok(relative
        .into_iter()
        .map(|path| base.join(path))
        .filter(|path| is_scenario(path))
        .collect())
}

fn walk(base: &Path, at: &Path, depth: usize, found: &mut Vec<String>) -> std::io::Result<()> {
    let entries = fs::read_dir(base.join(at))?;
    for entry in entries.flatten() {
        let path = at.join(entry.file_name());
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                // An unreadable subfolder is skipped, as Foundation's enumerator does.
                let _ = walk(base, &path, depth.saturating_add(1), found);
            }
        } else if kind.is_file() || (kind.is_symlink() && base.join(&path).is_file()) {
            found.push(path.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// A file that cannot be read or lexed counts as a scenario, so loading it reports the error.
fn is_scenario(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return true;
    };
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    match tokenize(&text, &name) {
        Ok(tokens) => !matches!(
            tokens.first().map(|t| &t.kind),
            Some(TokenKind::Identifier(word)) if word == "suite" || word == "environment"
        ),
        Err(_) => true,
    }
}
