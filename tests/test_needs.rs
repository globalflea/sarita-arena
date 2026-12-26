// Copyright (c) 2026 the Sarita project authors

//! The rule for parts that a copy of the workspace may lack (`common/needs.rs`).

#[path = "common/needs.rs"]
mod needs;

use std::path::Path;

use needs::part_in;

fn here(part: &str, strict: bool) -> Result<bool, String> {
    part_in(Path::new(env!("CARGO_MANIFEST_DIR")), part, strict)
}

#[test]
fn a_part_that_is_there_is_used_in_a_strict_run_too() {
    assert_eq!(here("tests/fixtures", false), Ok(true));
    assert_eq!(here("tests/fixtures", true), Ok(true));
    assert!(needs::needs("tests/common"));
}

#[test]
fn a_part_that_is_not_there_skips() {
    assert_eq!(here("tests/no such part", false), Ok(false));
}

#[test]
fn a_part_that_is_not_there_fails_a_strict_run_which_names_it() {
    let missing = here("tests/no such part", true).expect_err("strict");
    assert!(
        missing.contains("tests/no such part is missing"),
        "{missing}"
    );
}
