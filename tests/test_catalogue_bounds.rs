// Copyright (c) 2026 the Sarita project authors

//! The catalogue of OpenAPI documents that are large, deep, wrong or another format: bounds, files, problems, errors.

#[path = "common/catalogue.rs"]
mod form;

use std::time::Instant;

use form::body_of;
use sarita_arena::contract::{
    Catalogue, CatalogueError, MAX_ANSWER_BYTES, MAX_CATALOGUE_BYTES, MAX_CATALOGUE_FILES,
    MAX_DESCRIPTION, MAX_ENTRIES, MAX_FIELD_DEPTH, MAX_PROBLEMS,
};
use serde_json::{Map, Value as Json, json};

fn read(text: &str, filter: Option<&str>) -> Result<Catalogue, CatalogueError> {
    let started = Instant::now();
    let mut none = |_: &str| Err("no files here".to_owned());
    let catalogue = Catalogue::open_api("a.yaml", text, filter, &mut none);
    assert!(
        started.elapsed().as_secs() < 20,
        "took {:?}",
        started.elapsed()
    );
    catalogue
}

/// A document whose one operation takes `schema`.
fn taking(schema: Json, schemas: Json) -> String {
    json!({ "openapi": "3.1.0", "components": { "schemas": schemas }, "paths": { "/a": { "post": {
        "requestBody": { "content": { "application/json": { "schema": schema } } } } } } })
    .to_string()
}

fn body(text: &str) -> Json {
    let catalogue = read(text, None).expect("a catalogue").to_json();
    body_of(&catalogue["entries"][0]).expect("a body").clone()
}

#[test]
fn other_formats_are_named_and_refused() {
    for (text, found) in [
        ("swagger: '2.0'\npaths: {}", "Swagger 2.0"),
        ("swagger: 2.0\npaths: {}", "Swagger 2.0"),
        ("asyncapi: 2.6.0", "AsyncAPI 2.6.0"),
        ("openapi: 3.2.0", "OpenAPI 3.2.0"),
        ("openapi: 3.10.0", "OpenAPI 3.10.0"),
        ("title: Service", "no OpenAPI document"),
        ("- 1", "no JSON or YAML object"),
    ] {
        let error = read(text, None).expect_err(found);
        assert!(
            matches!(error, CatalogueError::NotOpenApi { .. }),
            "{error}"
        );
        assert!(error.to_string().contains(found), "{error}");
    }
    assert!(read("openapi: 3.0", None).is_ok() && read("openapi: 3.1.1", None).is_ok());
}

#[test]
fn text_that_does_not_parse_says_where() {
    for (text, line) in [
        ("openapi: 3.0.0\npaths: { a: [ }", 2),
        ("{\n \"openapi\":\n }", 3),
    ] {
        match read(text, None) {
            Err(CatalogueError::Unreadable { place, .. }) => {
                assert_eq!(place.map(|p| p.0), Some(line), "{text}");
            }
            other => panic!("{text}: {other:?}"),
        }
    }
}

#[test]
fn mistakes_that_leave_a_catalogue_are_listed_with_their_place() {
    let text = r##"openapi: 3.0.0
paths:
  /a/{id}:
    get:
      operationId: same
      parameters:
        - { in: query }
        - { name: x, in: nowhere }
    put: { operationId: same }
    post: 7
  /b: { $ref: "#/components/pathItems/None" }
"##;
    let catalogue = read(text, None).expect("a catalogue");
    let ids: Vec<&str> = catalogue.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["same", "PUT /a/{id}"]);
    // `{id}` has no parameter, so it is offered as text.
    let first = &catalogue.entries[0].fields[0];
    assert_eq!(
        (first.name.as_deref(), first.kind.as_str()),
        (Some("id"), "string")
    );
    let found = |part: &str| {
        let problem = catalogue.problems.iter().find(|p| p.message.contains(part));
        let problem = problem.unwrap_or_else(|| panic!("{part}: {:?}", catalogue.problems));
        (problem.at.as_str(), problem.place.map(|p| p.0))
    };
    assert_eq!(
        found("without 'name' or 'in'"),
        ("/paths/~1a~1{id}/get/parameters/0", Some(7))
    );
    assert_eq!(found("is no place"), ("/paths/~1a~1{id}/get", Some(8)));
    assert_eq!(
        found("used twice"),
        ("/paths/~1a~1{id}/put/operationId", Some(9))
    );
    assert_eq!(
        found("an operation is not an object"),
        ("/paths/~1a~1{id}/post", Some(10))
    );
    assert_eq!(found("a reference to nothing"), ("/paths/~1b", Some(11)));
    assert_eq!(
        found("which no parameter describes").0,
        "/paths/~1a~1{id}/get"
    );
}

#[test]
fn fields_deeper_than_the_bound_are_raw() {
    let mut schema = json!({ "type": "string" });
    for _ in 0..30 {
        schema = json!({ "type": "object", "properties": { "a": schema } });
    }
    let field = body(&taking(schema, json!({})));
    let (mut field, mut depth) = (&field, 0);
    while let Some(inner) = field["fields"].get(0) {
        (field, depth) = (inner, depth + 1);
    }
    assert_eq!(depth, MAX_FIELD_DEPTH);
    let reason = field["reason"].as_str().expect("a reason");
    assert!(reason.contains("levels deep"), "{reason}");
}

#[test]
fn a_document_built_to_blow_up_is_cut() {
    let mut schemas = Map::new();
    schemas.insert("S0".into(), json!({ "type": "string" }));
    for level in 1..15 {
        let inner = json!({ "$ref": format!("#/components/schemas/S{}", level - 1) });
        let names = (0..10).map(|n| (format!("p{n}"), inner.clone()));
        let properties = Json::Object(names.collect());
        schemas.insert(
            format!("S{level}"),
            json!({ "type": "object", "properties": properties }),
        );
    }
    let wide = body(&taking(
        json!({ "$ref": "#/components/schemas/S14" }),
        Json::Object(schemas),
    ));
    assert!(wide.to_string().contains("too large to list"), "not cut");

    let mut schemas = Map::new();
    schemas.insert(
        "S0".into(),
        json!({ "type": "object", "properties": { "a": { "type": "string" } } }),
    );
    for level in 1..30 {
        let inner = json!({ "$ref": format!("#/components/schemas/S{}", level - 1) });
        schemas.insert(format!("S{level}"), json!({ "allOf": [inner, inner] }));
    }
    let fan = body(&taking(
        json!({ "$ref": "#/components/schemas/S29" }),
        Json::Object(schemas),
    ));
    assert_eq!(fan["raw"], true, "{fan}");
    // References that lead to each other.
    let circle = json!({ "A": { "$ref": "#/components/schemas/B" }, "B": { "$ref": "#/components/schemas/A" } });
    let circle = body(&taking(json!({ "$ref": "#/components/schemas/A" }), circle));
    assert_eq!(
        (&circle["raw"], &circle["recursive"]),
        (&json!(true), &json!(true))
    );
}

#[test]
fn long_texts_and_values_are_cut_or_named() {
    let schema = json!({ "type": "string", "description": "é".repeat(5000), "default": "x".repeat(20_000), "example": "e" });
    let field = body(&taking(schema, json!({})));
    let text = field["description"].as_str().expect("a description");
    assert_eq!(text.chars().count(), MAX_DESCRIPTION + 1);
    assert_eq!(
        (field.get("default"), &field["omitted"]),
        (None, &json!(["default"]))
    );
    assert_eq!(field["example"], "e");
    let values: Vec<String> = (0..5000).map(|n| format!("value {n}")).collect();
    let field = body(&taking(
        json!({ "type": "string", "enum": values }),
        json!({}),
    ));
    assert!(
        field["reason"]
            .as_str()
            .is_some_and(|r| r.contains("'enum'")),
        "{field}"
    );
}

/// A document of `count` operations, each with a body of `fields` fields.
fn many(count: usize, fields: usize) -> String {
    let names = (0..fields).map(|n| (format!("field{n}"), json!({ "type": "string" })));
    let schema = json!({ "type": "object", "properties": names.collect::<Map<_, _>>() });
    let body = json!({ "content": { "application/json": { "schema": { "$ref": "#/components/schemas/S" } } } });
    let paths = (0..count).map(|n| {
        (
            format!("/items/{n}"),
            json!({ "post": { "requestBody": body } }),
        )
    });
    json!({ "openapi": "3.0.0", "components": { "schemas": { "S": schema } }, "paths": paths.collect::<Map<_, _>>() })
        .to_string()
}

#[test]
fn a_large_catalogue_is_cut_and_a_filter_narrows_it() {
    let text = many(MAX_ENTRIES + 10, 1);
    let all = read(&text, None).expect("a catalogue");
    assert_eq!(
        (all.entries.len(), all.total, all.truncated()),
        (MAX_ENTRIES, MAX_ENTRIES + 10, true)
    );
    let some = read(&text, Some("post /ITEMS/50")).expect("a catalogue");
    assert_eq!((some.entries.len(), some.truncated()), (11, false)); // 50, and 500 to 509
    let none = read(&text, Some("nothing")).expect("a catalogue");
    assert_eq!(
        (none.entries.len(), none.total, none.truncated()),
        (0, 0, false)
    );
    // Fewer entries, but too many bytes.
    let heavy = read(&many(400, 1000), None).expect("a catalogue");
    assert!(
        heavy.truncated() && !heavy.entries.is_empty(),
        "{}",
        heavy.entries.len()
    );
    let size = heavy.to_json().to_string().len();
    assert!(size < 3 * MAX_ANSWER_BYTES, "{size} bytes");
}

#[test]
fn a_document_over_the_bound_is_refused_and_so_are_too_many_files() {
    let text = format!("openapi: 3.0.0\n#{}", "x".repeat(MAX_CATALOGUE_BYTES));
    let error = read(&text, None).expect_err("too large");
    assert!(matches!(error, CatalogueError::TooLarge { .. }), "{error}");
    let files = (0..MAX_CATALOGUE_FILES + 1)
        .map(|n| (format!("f{n}"), json!({ "$ref": format!("{n}.json") })));
    let schema = json!({ "type": "object", "properties": files.collect::<Map<_, _>>() });
    let mut asked = 0;
    let mut one = |_: &str| {
        asked += 1;
        Ok("{ \"type\": \"string\" }".to_owned())
    };
    let catalogue = Catalogue::open_api("a.json", &taking(schema, json!({})), None, &mut one);
    let json = catalogue.expect("a catalogue").to_json().to_string();
    assert_eq!(asked, MAX_CATALOGUE_FILES);
    assert!(json.contains("more than 64 files"), "{json}");
    let broken: String = (0..200).map(|n| format!("  /p{n}: 7\n")).collect();
    let catalogue = read(&format!("openapi: 3.0.0\npaths:\n{broken}"), None).expect("a catalogue");
    assert_eq!(catalogue.problems.len(), MAX_PROBLEMS);
}
