// Copyright (c) 2026 the Sarita project authors

//! `fmt <file.arena> [--write | -w]`: the scenario in canonical form.

use std::path::Path;

use sarita_arena::lang::{LostCommentKind, first_lost_comment, parse_scenario, print_scenario};

use crate::args::{Parsed, Spec};
use crate::load::{absolute, file_name};
use crate::out::{out, write_atomically};
use crate::{EXIT_ERROR, EXIT_FAILED, EXIT_PASSED};

/// The options of `fmt`.
pub const SPEC: Spec = Spec {
    command: "fmt",
    values: &[],
    flags: &["--write", "-w"],
};

/// Prints `file` formatted, or with `--write` replaces it (refusing a file with ordinary comments or with
/// documentation comments attached to nothing, which the formatter would drop). Exit codes: 0 printed or written; 1 the file is not a scenario that can be formatted (a syntax
/// error, an environment or suite file) or `--write` refused it, so nothing was written; 2 the file cannot be read
/// or written, or is read-only.
pub fn run(file: &str, parsed: &Parsed) -> u8 {
    let in_place = parsed.flag("--write") || parsed.flag("-w");
    let path = absolute(file);
    if !path.is_file() {
        out(&format!("❌ Error: File not found at '{file}'"));
        return EXIT_ERROR;
    }
    let name = file_name(&path);
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            out(&format!("❌ Formatting Error: {error}"));
            return EXIT_ERROR;
        }
    };
    let formatted = match parse_scenario(&content, &name) {
        Ok(scenario) => print_scenario(&scenario),
        Err(error) => {
            out(&format!("❌ Formatting Error: {error}"));
            return EXIT_FAILED;
        }
    };
    if !in_place {
        out(&formatted);
        return EXIT_PASSED;
    }
    if let Ok(Some(comment)) = first_lost_comment(&content, &name) {
        let (what, hint) = match comment.kind {
            LostCommentKind::Ordinary => (
                "comments",
                "documentation comments (///) before a declaration are kept",
            ),
            LostCommentKind::Unattached => (
                "a documentation comment that is not directly before a declaration",
                "move it directly before the declaration it describes",
            ),
        };
        let at = comment.position;
        out(&format!(
            "❌ Refusing to format '{name}' in place: it contains {what} (first at {name}:{}:{}), which the \
             formatter would delete ({hint}). Run without --write to see the formatted text.",
            at.line, at.column
        ));
        return EXIT_FAILED;
    }
    // The file is replaced by renaming a new one over it, which a read-only file would not stop.
    if std::fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
        out(&format!(
            "❌ Formatting Error: cannot write '{name}': the file is read-only"
        ));
        return EXIT_ERROR;
    }
    match write_atomically(Path::new(&path), &formatted) {
        Ok(()) => {
            out(&format!("✨ Formatted '{name}' in-place."));
            EXIT_PASSED
        }
        Err(error) => {
            out(&format!("❌ Formatting Error: {error}"));
            EXIT_ERROR
        }
    }
}
