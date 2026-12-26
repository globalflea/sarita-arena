// Copyright (c) 2026 the Sarita project authors

//! Where output goes, and how files are written.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// Writes progress and reports. Write errors (a closed pipe) are ignored: output is best effort, the exit code is
/// what counts.
#[derive(Debug, Clone, Copy)]
pub struct Console {
    /// `--report json`: stdout carries only the JSON document, progress goes to stderr.
    pub json: bool,
}

impl Console {
    /// Progress for a human: stdout, or stderr in JSON mode.
    pub fn say(&self, line: &str) {
        if self.json {
            err(line);
        } else {
            out(line);
        }
    }
}

/// A line on stdout.
pub fn out(line: &str) {
    let mut stdout = io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
}

/// Text on stdout as it is (no newline added).
pub fn out_raw(text: &str) {
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
}

/// A line on stderr.
pub fn err(line: &str) {
    let mut stderr = io::stderr().lock();
    let _ = writeln!(stderr, "{line}");
}

/// Writes `contents` to `path` atomically: into a temporary file in the same folder, then renamed over `path`, so
/// a reader never sees half a file and a failed write leaves the old one.
pub fn write_atomically(path: &Path, contents: &str) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file path"))?;
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(format!(".tmp-{}", std::process::id()));
    let temporary = path.with_file_name(temporary_name);
    let written = fs::write(&temporary, contents).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// The working directory, for showing paths under it relative to it.
pub fn working_directory() -> String {
    std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "/".to_owned())
}

/// `line` with paths under the working directory shown relative to it.
pub fn display(line: &str) -> String {
    sarita_arena::explore::relative_paths(line, &working_directory())
}
