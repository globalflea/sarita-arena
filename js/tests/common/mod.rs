// Copyright (c) 2026 the Sarita project authors

//! Scratch folders for module files.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A new empty folder under the system's temporary folder.
pub fn scratch() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("arena-js-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

/// Writes `text` to `name` in `dir` and returns the path.
pub fn write(dir: &std::path::Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("folder");
    }
    std::fs::write(&path, text).expect("write");
    path
}

/// A random source that always gives `x`.
pub fn fixed(x: f64) -> Box<dyn FnMut() -> f64> {
    Box::new(move || x)
}

/// A module file with `source` in a new folder.
pub fn module(source: &str) -> PathBuf {
    write(&scratch(), "m.mjs", source)
}
