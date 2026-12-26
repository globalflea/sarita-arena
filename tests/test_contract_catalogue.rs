// Copyright (c) 2026 the Sarita project authors

//! The catalogue of an OpenAPI document: the order of the file, operations, parameters and answers. (Fields:
//! `test_catalogue_schemas.rs`; bounds, files and errors: `test_catalogue_bounds.rs`.)

#[path = "common/catalogue.rs"]
mod form;

use form::{SERVICE, at, body_of, entry, names, read};
use serde_json::{Value as Json, json};

#[test]
fn everything_is_in_the_order_of_the_file() {
    let catalogue = read(SERVICE);
    let ids: Vec<&Json> = catalogue["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["id"])
        .collect();
    // By tag as declared, then as they appear; untagged last.
    assert_eq!(
        ids,
        [
            "createItem",
            "listItems",
            "DELETE /items/{id}",
            "GET /status"
        ]
    );
    let tags = json!([{ "name": "write", "description": "Changes" }, { "name": "read" }, { "name": "other" }]);
    assert_eq!(catalogue["tags"], tags);
    // Neither is sorted by name: a sorted map would fail here.
    let create = body_of(entry(&catalogue, "createItem")).expect("a body");
    assert_eq!(
        names(create),
        ["zeta", "colour", "secret", "size", "amount", "lines"]
    );
    let list = entry(&catalogue, "listItems");
    assert_eq!(names(list), ["zone", "X-Trace", "session", "after"]);
    let statuses: Vec<&Json> = list["answers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| &a["status"])
        .collect();
    assert_eq!(statuses, ["default", "200"]);
    // JSON keeps its order too.
    let json = r#"{"openapi":"3.1.0","paths":{"/z":{"post":{"requestBody":{"content":{"application/json":
        {"schema":{"type":"object","properties":{"q":{"type":"string"},"b":{"type":"string"},"m":{"type":"string"}}}}}}}},"/a":{"get":{}}}}"#;
    let catalogue = read(json);
    assert_eq!(
        names(body_of(&catalogue["entries"][0]).unwrap()),
        ["q", "b", "m"]
    );
    assert_eq!(catalogue["entries"][1]["id"], "GET /a");
}

#[test]
fn an_operation_says_what_it_is() {
    let catalogue = read(SERVICE);
    assert_eq!(
        (&catalogue["title"], &catalogue["version"]),
        (&json!("Service"), &json!("1.0"))
    );
    assert_eq!(
        (&catalogue["total"], &catalogue["truncated"]),
        (&json!(4), &json!(false))
    );
    let create = entry(&catalogue, "createItem");
    let said = (
        &create["method"],
        &create["path"],
        &create["deprecated"],
        &create["description"],
    );
    assert_eq!(
        said,
        (
            &json!("POST"),
            &json!("/items"),
            &json!(true),
            &json!("Creates one.")
        )
    );
    assert_eq!(create["tags"], json!(["write", "other"]));
    let types = json!([{ "name": "application/json", "form": true }, { "name": "application/xml", "form": false }]);
    assert_eq!(create["contentTypes"], types);
    assert_eq!(entry(&catalogue, "listItems")["summary"], "List items");
}

#[test]
fn parameters_have_their_place_and_the_operation_replaces_those_of_the_path() {
    let catalogue = read(SERVICE);
    let list = entry(&catalogue, "listItems");
    let zone = at(list, &["zone"]);
    let sent = (
        &zone["in"],
        &zone["style"],
        &zone["explode"],
        &zone["item"]["type"],
    );
    assert_eq!(
        sent,
        (
            &json!("query"),
            &json!("form"),
            &json!(false),
            &json!("string")
        )
    );
    let trace = at(list, &["X-Trace"]);
    assert_eq!(
        (&trace["in"], &trace["example"]),
        (&json!("header"), &json!("t-1"))
    );
    assert_eq!(
        at(list, &["session"])["reason"],
        "a form cannot show a cookie"
    );
    let after = json!({ "name": "after", "in": "query", "path": "", "type": "string", "format": "date",
        "required": true, "deprecated": true, "description": "Where to start" });
    assert_eq!(at(list, &["after"]), &after);
    let delete = entry(&catalogue, "DELETE /items/{id}");
    assert_eq!(names(delete), ["verbose", "id"]);
    assert_eq!(at(delete, &["verbose"])["type"], "boolean");
    assert_eq!(at(delete, &["id"])["required"], true);
}

#[test]
fn read_only_fields_are_for_answers_and_write_only_ones_for_requests() {
    let catalogue = read(SERVICE);
    let create = entry(&catalogue, "createItem");
    assert!(!names(body_of(create).unwrap()).contains(&"id"));
    let answer = &create["answers"][0]["body"];
    assert_eq!(
        names(answer),
        ["zeta", "id", "colour", "size", "amount", "lines"]
    );
    assert_eq!(at(answer, &["id"])["readOnly"], true);
}

#[test]
fn answers_have_their_body_as_fields() {
    let catalogue = read(SERVICE);
    let list = &entry(&catalogue, "listItems")["answers"];
    assert_eq!(list[0]["contentType"], "application/problem+json");
    assert_eq!(names(&list[0]["body"]), ["why"]);
    assert_eq!(
        (&list[1]["body"]["type"], &list[1]["description"]),
        (&json!("array"), &json!("Items"))
    );
    let up = &entry(&catalogue, "GET /status")["answers"][0];
    assert_eq!(up, &json!({ "status": "200", "description": "Up" }));
}
