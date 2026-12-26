// Copyright (c) 2026 the Sarita project authors

//! The User Guide's adapter chapter shows
//! `examples/counter-adapter.rs` in full: the code block must be the file, word for word, so the guide cannot show
//! code that no longer compiles.

#[path = "../../../tests/common/needs.rs"]
mod needs;

use std::path::Path;

use needs::{GUIDE, needs};

const MARKER: &str = "// ▶ Sarita Arena/adapters/adapter-kit/examples/counter-adapter.rs\n";

#[test]
fn the_guide_shows_the_counter_adapter_as_it_is() {
    if !needs(GUIDE) {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let guide = root.join("../../Docs/UserGuide/18a-adapters.md");
    let chapter = std::fs::read_to_string(&guide).expect("chapter 18A");
    let source = std::fs::read_to_string(root.join("examples/counter-adapter.rs")).unwrap();
    let start = chapter
        .find(MARKER)
        .expect("the chapter has the marked code block")
        + MARKER.len();
    let length = chapter[start..].find("```").expect("the code block ends");
    assert_eq!(
        &chapter[start..start + length],
        source,
        "18a-adapters.md shows another counter-adapter.rs than examples/counter-adapter.rs: copy the file into it"
    );
}
