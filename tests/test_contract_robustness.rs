// Copyright (c) 2026 the Sarita project authors

//! Untrusted contract files: alias bombs, deep nesting, reference cycles and fan-outs, huge and garbage files are
//! located errors (or stay unresolved), quickly, never a crash or a hang.

mod common;

use std::time::Instant;

use common::scratch_folder;
use sarita_arena::contract::{ApiContract, ContractError, MAX_SPEC_BYTES, parse_spec};

fn quickly<T>(f: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let out = f();
    assert!(
        started.elapsed().as_secs() < 30,
        "took {:?}",
        started.elapsed()
    );
    out
}

#[test]
fn a_yaml_alias_bomb_is_an_error_not_gigabytes() {
    let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for i in 1..12 {
        let p = i - 1;
        text.push_str(&format!(
            "a{i}: &a{i} [*a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}]\n"
        ));
    }
    let error = quickly(|| parse_spec(&text, "bomb.yaml")).expect_err("a bomb");
    assert!(
        error.to_string().contains("aliases are expanded"),
        "{error}"
    );
}

#[test]
fn deep_nesting_and_garbage_are_located_errors() {
    let deep_yaml = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    let error = quickly(|| parse_spec(&deep_yaml, "deep.yaml")).expect_err("deep");
    let text = error.to_string();
    assert!(
        text.contains("nested more than") || text.contains("recursion limit"),
        "{text}"
    );
    let deep_json = format!("{}1{}", "{\"a\":".repeat(10_000), "}".repeat(10_000));
    assert!(quickly(|| parse_spec(&deep_json, "deep.json")).is_err());
    for garbage in [
        "\u{0}\u{1}\u{2}: [",
        "key: [unclosed",
        "{ not json",
        "a: b: c",
    ] {
        let error = parse_spec(garbage, "g.yaml").expect_err(garbage);
        assert!(
            matches!(error, ContractError::Unreadable { .. }),
            "{garbage}: {error}"
        );
    }
    assert!(matches!(
        parse_spec("# only a comment\n", "c.yaml"),
        Err(ContractError::NotADocument(_))
    ));
    assert!(parse_spec("a: 1\n---\nb: 2\n", "two.yaml").is_err());
}

#[test]
fn reference_cycles_across_files_stay_unresolved_and_fan_outs_are_bounded() {
    let dir = scratch_folder("refs");
    std::fs::write(
        dir.join("main.yaml"),
        "openapi: 3.1.0\ninfo: { title: Cycle }\npaths:\n  /x:\n    post:\n      requestBody: { content: { application/json: { schema: { $ref: \"a.yaml#/A\" } } } }\n      responses: {}\n",
    )
    .expect("write");
    std::fs::write(
        dir.join("a.yaml"),
        "A: { type: object, properties: { b: { $ref: \"b.yaml#/B\" } } }\n",
    )
    .expect("write");
    std::fs::write(
        dir.join("b.yaml"),
        "B: { type: object, properties: { a: { $ref: \"a.yaml#/A\" } } }\n",
    )
    .expect("write");
    let contract = quickly(|| ApiContract::load(&dir.join("main.yaml"))).expect("cycle loads");
    let request = contract.operations[0].request.clone().expect("request");
    assert!(
        request.canonical_json().contains("\"$ref\""),
        "the cycle stays a reference"
    );

    // Every level refers to the next one twice: 2^40 values if expanded.
    let mut text = String::from(
        "openapi: 3.1.0\ninfo: { title: Fan }\npaths:\n  /x:\n    post:\n      requestBody: { content: { application/json: { schema: { $ref: \"#/components/schemas/L0\" } } } }\n      responses: {}\ncomponents:\n  schemas:\n",
    );
    for i in 0..40 {
        let n = i + 1;
        text.push_str(&format!("    L{i}: {{ type: object, properties: {{ a: {{ $ref: \"#/components/schemas/L{n}\" }}, b: {{ $ref: \"#/components/schemas/L{n}\" }} }} }}\n"));
    }
    text.push_str("    L40: { type: string }\n");
    let error = quickly(|| ApiContract::parse(&text, "fan.yaml")).expect_err("fan-out");
    assert!(matches!(error, ContractError::TooLarge { .. }), "{error}");
}

#[test]
fn unreadable_referenced_files_huge_files_and_missing_files_are_errors() {
    let dir = scratch_folder("refs-missing");
    std::fs::write(
        dir.join("main.yaml"),
        "openapi: 3.1.0\ninfo: { title: Missing }\npaths:\n  /x:\n    get:\n      responses: { \"200\": { description: ok, content: { application/json: { schema: { $ref: \"nowhere.yaml#/X\" } } } } }\n",
    )
    .expect("write");
    let error = ApiContract::load(&dir.join("main.yaml")).expect_err("missing reference");
    assert!(matches!(error, ContractError::Reference { .. }), "{error}");
    assert!(error.to_string().contains("nowhere.yaml"), "{error}");
    let huge = dir.join("huge.yaml");
    let size = usize::try_from(MAX_SPEC_BYTES)
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    std::fs::write(&huge, "#".repeat(size)).expect("write");
    let error = ApiContract::load(&huge).expect_err("huge");
    assert!(error.to_string().contains("larger than"), "{error}");
    assert!(ApiContract::load(&dir.join("absent.yaml")).is_err());
}
