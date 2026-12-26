// Copyright (c) 2026 the Sarita project authors

//! The User Guide (`Docs/UserGuide/`) cannot silently rot: every relative link in it resolves (to a file or folder
//! of the workspace, and to a heading where it names one), and the code chapter 23 shows is the example that builds
//! and runs (`harness/guide_run.rs`), word for word. (Chapter 18A's adapter is kept equal by the adapter library's
//! own `tests/guide.rs`; the examples run in `Docs/UserGuide/examples/run-all.sh`.)

#[path = "common/needs.rs"]
mod needs;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use needs::{GUIDE, needs};

fn guide() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(GUIDE)
}

/// The guide's Markdown files: the chapters, the index and the examples' README.
fn pages() -> Vec<PathBuf> {
    let mut pages: Vec<PathBuf> = std::fs::read_dir(guide())
        .expect("the guide's folder")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "md"))
        .collect();
    pages.push(guide().join("examples/README.md"));
    pages.sort();
    pages
}

/// The text outside fenced code blocks (links in code are not links).
fn prose(text: &str) -> String {
    let mut inside = false;
    let mut kept = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            inside = !inside;
        } else if !inside {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

/// The targets of `[text](target)` links, in order.
fn links(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        rest = &rest[at + 2..];
        if let Some(end) = rest.find(')') {
            found.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
    }
    found
}

/// GitHub's anchor of a heading: lower case, spaces as `-`, punctuation and symbols dropped.
fn anchor(heading: &str) -> String {
    heading
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

fn anchors(page: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(page).expect("a page");
    prose(&text)
        .lines()
        .filter_map(|line| line.strip_prefix('#'))
        .map(|line| anchor(line.trim_start_matches('#').trim()))
        .collect()
}

#[test]
fn every_relative_link_of_the_guide_resolves() {
    if !needs(GUIDE) {
        return;
    }
    let mut broken = Vec::new();
    let mut checked = 0;
    for page in pages() {
        let text = std::fs::read_to_string(&page).expect("a page");
        let folder = page.parent().expect("a folder");
        for target in links(&prose(&text)) {
            if target.starts_with("http://")
                || target.starts_with("https://")
                || target.starts_with("mailto:")
            {
                continue;
            }
            checked += 1;
            let (path, fragment) = target.split_once('#').unwrap_or((target.as_str(), ""));
            let file = if path.is_empty() {
                page.clone()
            } else {
                folder.join(path)
            };
            let name = page
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !file.exists() {
                broken.push(format!("{name}: {target} (no such file)"));
            } else if !fragment.is_empty() && !anchors(&file).contains(fragment) {
                broken.push(format!("{name}: {target} (no such heading)"));
            }
        }
    }
    assert!(
        checked > 30,
        "only {checked} links found: is the link reader broken?"
    );
    assert!(
        broken.is_empty(),
        "broken links in the User Guide:\n{}",
        broken.join("\n")
    );
}

#[test]
fn chapter_23_shows_the_example_that_builds_word_for_word() {
    if !needs(GUIDE) {
        return;
    }
    const MARKER: &str = "// ▶ harness/guide_run.rs\n";
    let chapter = std::fs::read_to_string(guide().join("23-rust-api.md")).expect("chapter 23");
    let source =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("harness/guide_run.rs"))
            .expect("harness/guide_run.rs");
    let start = chapter
        .find(MARKER)
        .expect("the chapter has the marked code block")
        + MARKER.len();
    let length = chapter[start..].find("```").expect("the code block ends");
    assert_eq!(
        &chapter[start..start + length],
        source,
        "23-rust-api.md shows another guide_run.rs than harness/guide_run.rs: copy the file into it"
    );
    // The block ends right after the file (a fence with a language after it would not close it).
    assert!(
        chapter[start + length..].starts_with("```\n"),
        "the code block of 23-rust-api.md goes on after harness/guide_run.rs"
    );
}

#[test]
fn chapter_18c_shows_its_examples_word_for_word() {
    if !needs(GUIDE) {
        return;
    }
    const MARKER: &str = "// ▶ examples/described/";
    let chapter = std::fs::read_to_string(guide().join("18c-described-protocols.md"));
    let chapter = chapter.expect("chapter 18C");
    let mut blocks = chapter.split(MARKER);
    blocks.next();
    let mut checked = 0;
    for block in blocks {
        let (name, rest) = block.split_once('\n').expect("a file name on its line");
        let shown = &rest[..rest.find("```").expect("the code block ends")];
        let file = guide().join("examples/described").join(name);
        let source = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            source.contains(shown),
            "18c-described-protocols.md shows what {name} does not have:\n{shown}"
        );
        checked += 1;
    }
    assert!(
        checked >= 16,
        "only {checked} examples found in chapter 18C"
    );
}

#[test]
fn the_guide_names_no_chapter_file_that_is_gone() {
    if !needs(GUIDE) {
        return;
    }
    // Chapter 23 was `23-swift-api.md` before the guide described the Rust tool only.
    for page in pages() {
        let text = std::fs::read_to_string(&page).expect("a page");
        assert!(
            !text.contains("23-swift-api"),
            "{} links the old chapter 23",
            page.display()
        );
    }
}
