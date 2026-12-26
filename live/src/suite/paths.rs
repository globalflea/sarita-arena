// Copyright (c) 2026 the Sarita project authors

//! Paths of a suite: absolute and relative forms, file names, and the shell-hook rule (only from suite files inside
//! the project folder).

use std::path::{Path, PathBuf};

use super::SuiteError;
use crate::env::normalized;

pub(super) fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

pub(super) fn relative(file: &Path, base: &Path) -> String {
    file.strip_prefix(base)
        .map_or_else(|_| file.display().to_string(), |p| p.display().to_string())
}

/// Shell hooks only from suite files inside the project folder (symbolic links resolved on both sides).
pub(super) fn check_inside(directory: &Path, root: &Path, suite: &Path) -> Result<(), SuiteError> {
    let resolve = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| normalized(&absolute(p)));
    let (dir, top) = (resolve(directory), resolve(root));
    if dir.starts_with(&top) {
        return Ok(());
    }
    let shown = if suite.as_os_str().is_empty() {
        dir.display().to_string()
    } else {
        suite.display().to_string()
    };
    Err(SuiteError::ShellOutsideProject {
        suite: shown,
        root: top.display().to_string(),
    })
}
