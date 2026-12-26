// Copyright (c) 2026 the Sarita project authors

//! Where descriptions are looked for, and the ones found there.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::LiveError;

/// The environment variable that lists folders of protocol packs, separated as in `PATH`.
pub const VARIABLE: &str = "SARITA_ARENA_PROTOCOLS";

/// The folder of packs beside an environment file and in the current directory.
const FOLDER: &str = "Protocols";

/// The file that makes a folder a pack.
const DESCRIPTION: &str = "protocol.awire";

/// The folders that hold packs, in the order they are looked in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPath {
    /// Each folder, and who asked for it by name (`--protocols`, the variable): then it has to be there.
    folders: Vec<(PathBuf, Option<&'static str>)>,
}

impl SearchPath {
    /// The folders `given` on the command line, those listed in `variable` (the value of [`VARIABLE`]), `Protocols/` in
    /// `beside` (the environment file's folder), and `Protocols/` in the current directory.
    pub fn new(given: &[PathBuf], variable: Option<&OsStr>, beside: Option<&Path>) -> SearchPath {
        let mut folders: Vec<(PathBuf, Option<&'static str>)> = given
            .iter()
            .map(|folder| (folder.clone(), Some("--protocols")))
            .collect();
        let listed = variable.into_iter().flat_map(std::env::split_paths);
        folders.extend(
            listed
                .filter(|folder| !folder.as_os_str().is_empty())
                .map(|folder| (folder, Some(VARIABLE))),
        );
        folders.extend(beside.map(|folder| (folder.join(FOLDER), None)));
        folders.push((PathBuf::from(FOLDER), None));
        SearchPath { folders }
    }

    /// The folders, in order.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        self.folders.iter().map(|(folder, _)| folder.as_path())
    }

    /// The description of every pack: folder by folder, by name within one. A folder reached twice counts once.
    ///
    /// # Errors
    /// A folder that was asked for by name and cannot be read.
    pub(super) fn descriptions(&self) -> Result<Vec<PathBuf>, LiveError> {
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        for (folder, asked) in &self.folders {
            let entries = match (std::fs::read_dir(folder), asked) {
                (Ok(entries), _) => entries,
                (Err(_), None) if !folder.is_dir() => continue,
                (Err(error), asked) => {
                    return Err(LiveError::Load(format!(
                        "cannot read the folder of protocol packs '{}'{}: {error}",
                        folder.display(),
                        asked.map_or(String::new(), |by| format!(" ({by})"))
                    )));
                }
            };
            let mut files: Vec<PathBuf> = entries
                .filter_map(|entry| Some(entry.ok()?.path().join(DESCRIPTION)))
                .filter(|file| file.is_file())
                .collect();
            files.sort();
            for file in files {
                let same = std::fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
                if seen.insert(same) {
                    found.push(file);
                }
            }
        }
        Ok(found)
    }
}
