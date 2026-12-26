// Copyright (c) 2026 the Sarita project authors

//! JSON Schema validation with Ajv (Swift `SchemaValidatorTests`), and its limits.

use sarita_arena_js::{Dialect, SchemaValidator, SchemaViolation, ValidatorError};

const SCHEMA: &str = r#"{"type":"object","required":["id","bay"],"properties":{"id":{"type":"string","pattern":"^O-[0-9]+$"},"bay":{"type":"integer","format":"int32"},"at":{"type":"string","format":"date-time"},"kind":{"enum":["store","fetch"]}}}"#;

#[test]
fn ajv_checks_types_required_enum_pattern_formats_and_nullable() {
    let mut v = SchemaValidator::new();
    let ok = v
        .validate(
            r#"{"id":"O-1","bay":3,"at":"2026-11-08T10:00:00Z","kind":"store"}"#,
            SCHEMA,
            Dialect::Draft2020,
        )
        .expect("validate");
    assert!(ok.is_empty(), "{ok:?}");
    let bad = v
        .validate(
            r#"{"id":"X","bay":"3","at":"yesterday","kind":"move"}"#,
            SCHEMA,
            Dialect::Draft2020,
        )
        .expect("validate");
    let mut keywords: Vec<&str> = bad.iter().map(|x| x.keyword.as_str()).collect();
    keywords.sort_unstable();
    assert_eq!(keywords, ["enum", "format", "pattern", "type"]);
    assert!(bad.contains(&SchemaViolation {
        path: "/bay".into(),
        keyword: "type".into(),
        message: "must be integer".into(),
    }));
    let mut missing: Vec<String> = v
        .validate("{}", SCHEMA, Dialect::Draft2020)
        .expect("validate")
        .iter()
        .map(ToString::to_string)
        .collect();
    missing.sort();
    assert_eq!(
        missing,
        [
            "(body) must have required property 'bay'",
            "(body) must have required property 'id'"
        ]
    );
    let nullable = v
        .validate(
            "null",
            r#"{"type":"integer","nullable":true}"#,
            Dialect::Draft07,
        )
        .expect("validate");
    assert!(nullable.is_empty());
    let unusable = v.validate("1", r##"{"$ref":"#/nowhere"}"##, Dialect::Draft2020);
    assert!(
        matches!(unusable, Err(ValidatorError::UnusableSchema(_))),
        "{unusable:?}"
    );
}

#[test]
fn documents_resolve_references_and_survive_a_cache_restart() {
    let mut v = SchemaValidator::new();
    let document = r##"{"components":{"schemas":{"Job":{"type":"object","required":["id"],"properties":{"id":{"type":"string"},"next":{"$ref":"#/components/schemas/Job"}}}}}}"##;
    v.add_document(document, "urn:arena:test", Dialect::Draft2020)
        .expect("add");
    let schema = r##"{"$ref":"urn:arena:test#/components/schemas/Job"}"##;
    let found = v
        .validate(r#"{"id":"a","next":{"id":4}}"#, schema, Dialect::Draft2020)
        .expect("validate");
    assert_eq!(
        found.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["/next/id must be string"]
    );
    // More distinct schemas than the cache keeps: the engine restarts and the document is registered again.
    for n in 0..300 {
        let schema = format!(r#"{{"type":"integer","minimum":{n}}}"#);
        let errors = v
            .validate("10", &schema, Dialect::Draft07)
            .expect("validate");
        assert_eq!(errors.is_empty(), n <= 10, "{n}");
    }
    let again = v
        .validate(r#"{"id":"a","next":{"id":4}}"#, schema, Dialect::Draft2020)
        .expect("validate");
    assert_eq!(again.len(), 1);
}

#[test]
fn deep_huge_and_hostile_schemas_are_errors_not_crashes() {
    let mut v = SchemaValidator::new();
    // 32 levels of nesting (64 schema levels) compile within the stack limit, on any thread. How deep fits depends
    // on the platform's frame sizes (`examples/stack_probe.rs`, 2026-11-15): 56 on macOS arm64, 40 on Linux arm64,
    // 32 on Linux x86-64.
    let mut schema = String::from(r#"{"type":"integer"}"#);
    let mut value = String::from("1");
    for _ in 0..32 {
        schema = format!(r#"{{"type":"object","properties":{{"a":{schema}}}}}"#);
        value = format!(r#"{{"a":{value}}}"#);
    }
    assert!(
        v.validate(&value, &schema, Dialect::Draft2020)
            .expect("deep")
            .is_empty()
    );
    // Thousands of levels: the stack limit stops it with an error.
    let mut deep = String::from("{}");
    for _ in 0..20_000 {
        deep = format!(r#"{{"items":{deep}}}"#);
    }
    assert!(v.validate("[]", &deep, Dialect::Draft2020).is_err());
    // A catastrophic regular expression is interrupted.
    let started = std::time::Instant::now();
    let redos = v.validate(
        &format!("\"{}b\"", "a".repeat(40)),
        r#"{"type":"string","pattern":"^(a+)+$"}"#,
        Dialect::Draft2020,
    );
    assert!(started.elapsed().as_secs() < 60);
    assert!(matches!(redos, Err(ValidatorError::Engine(_))), "{redos:?}");
    // Not JSON at all.
    assert!(v.validate("1", "not json", Dialect::Draft07).is_err());
    // The validator is still usable.
    assert!(
        v.validate("1", r#"{"type":"integer"}"#, Dialect::Draft07)
            .expect("ok")
            .is_empty()
    );
}
