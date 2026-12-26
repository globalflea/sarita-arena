// Copyright (c) 2026 the Sarita project authors

//! A copy of this workspace may lack parts of it: the published copy has no User Guide, for one. A test that needs
//! such a part asks here first, in one line: `if !needs(GUIDE) { return; }`. The rule: a part that is there is used;
//! a part that is **not there** (its folder does not exist) skips the test, with a line that names the part; with
//! `ARENA_CI_STRICT=1` it fails the test instead. No variable can ask for a skip. `Tools/parts.sh` is the same rule for
//! the check's scripts. Every crate's tests include this one file (`#[path = "…"] mod needs;`).

#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};

/// The User Guide: its chapters and its examples.
pub const GUIDE: &str = "Docs/UserGuide";
/// The User Guide's worked example.
pub const WORKED_EXAMPLE: &str = "Examples/WorkedExample";
/// The design notes.
pub const DESIGN: &str = "Docs/Design";

/// This workspace's folder, from any of its crates.
fn workspace() -> PathBuf {
    let start = Path::new(env!("CARGO_MANIFEST_DIR"));
    start
        .ancestors()
        .find(|folder| folder.join("tests/common/needs.rs").is_file())
        .unwrap_or(start)
        .to_path_buf()
}

/// The rule itself: whether `part` is under `root`; under `strict`, a missing one is an error that names it.
pub fn part_in(root: &Path, part: &str, strict: bool) -> Result<bool, String> {
    match root.join(part).exists() {
        true => Ok(true),
        false if strict => Err(format!(
            "ARENA_CI_STRICT=1 and {part} is missing: a strict run may skip nothing"
        )),
        false => Ok(false),
    }
}

/// Whether `part` (a path in the workspace) is in this copy. When not, says so and gives `false`; with
/// `ARENA_CI_STRICT=1` the test fails.
pub fn needs(part: &str) -> bool {
    let strict = std::env::var("ARENA_CI_STRICT").as_deref() == Ok("1");
    let present = part_in(&workspace(), part, strict).unwrap_or_else(|missing| panic!("{missing}"));
    if !present {
        let thread = std::thread::current();
        let test = thread.name().unwrap_or("a test");
        // Written past the test harness's capture, which shows the output of failed tests only.
        let line = format!("skipped: needs {part}, which is not in this copy ({test})\n");
        let _ = std::io::stderr().write_all(line.as_bytes());
    }
    present
}

/// Whether the guide's and the worked example's files are both here. They are most of the corpus, so a test that counts
/// what it saw expects less without them.
pub fn whole_corpus() -> bool {
    let guide = needs(GUIDE);
    needs(WORKED_EXAMPLE) && guide
}
