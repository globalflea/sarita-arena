// Copyright (c) 2026 the Sarita project authors

//! Helpers shared by the integration tests: the `.arena` corpus (the User Guide's examples, `Examples/` and the
//! test fixtures copied from the Swift package) and scratch folders.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The folder the corpus paths are relative to: this workspace.
pub fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.arena` file under the guide's examples, `Examples/` and `tests/fixtures/`, sorted, relative to the
/// workspace.
pub fn corpus() -> Vec<PathBuf> {
    let root = corpus_root();
    let mut files = Vec::new();
    for folder in ["Docs/UserGuide/examples", "Examples", "tests/fixtures"] {
        collect(&root.join(folder), &mut files);
    }
    files.sort();
    files
        .into_iter()
        .filter_map(|file| file.strip_prefix(&root).ok().map(Path::to_path_buf))
        .collect()
}

fn collect(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "node_modules") {
                continue;
            }
            collect(&path, files);
        } else if path.extension().is_some_and(|e| e == "arena") {
            files.push(path);
        }
    }
}

/// Reads a corpus file (path relative to the workspace).
pub fn read(relative: &Path) -> String {
    std::fs::read_to_string(corpus_root().join(relative))
        .unwrap_or_else(|e| panic!("{}: {e}", relative.display()))
}

/// A new empty folder under the system temporary folder, unique to this process and call.
pub fn scratch_folder(name: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("arena-rs-{}-{name}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("create scratch folder");
    folder
}

/// Writes `text` to `folder/name`.
pub fn write(folder: &Path, name: &str, text: &str) -> PathBuf {
    let path = folder.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create folder");
    }
    std::fs::write(&path, text).expect("write file");
    path
}

pub mod bench;
pub mod explore;
pub mod needs;
pub mod outside;
pub mod runs;
