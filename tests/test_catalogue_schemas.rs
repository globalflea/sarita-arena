// Copyright (c) 2026 the Sarita project authors

//! A schema of an OpenAPI document as fields: everything it states, `allOf`, what is left to the raw editor, recursion;
//! and that a body built from the fields is valid for the schema.

#[path = "common/catalogue.rs"]
mod form;

use form::{Build, SERVICE, at, body_of, entry, names, read, value};
use sarita_arena::contract::{ApiContract, SchemaValidator, check, prepare};
use sarita_arena::value::decode_json;
use serde_json::{Value as Json, json};

/// The body field of a document whose one operation takes `schema` (as JSON or YAML in one line).
fn body(version: &str, schema: &str) -> Json {
    let text = format!(
        r##"{{ openapi: {version}, paths: {{ /a: {{ post: {{ requestBody: {{ content: {{ application/json: {{ schema: {schema} }} }} }} }} }} }},
        components: {{ schemas: {{
          A: {{ type: object, required: [x], properties: {{ y: {{ type: string }}, x: {{ type: integer }} }} }},
          B: {{ properties: {{ b: {{ $ref: "#/components/schemas/A" }}, a: {{ type: string }} }} }},
          Text: {{ type: string, minLength: 2, default: aa, description: inner }},
          Tree: {{ type: object, properties: {{ label: {{ type: string }}, children: {{ type: array, items: {{ $ref: "#/components/schemas/Tree" }} }} }} }} }} }} }}"##
    );
    // A flow mapping starts with `{`, which is JSON to the reader: a comment makes it YAML.
    let catalogue = read(&format!("# YAML\n{text}"));
    body_of(&catalogue["entries"][0]).expect("a body").clone()
}

#[test]
fn a_field_carries_everything_the_schema_states() {
    let catalogue = read(SERVICE);
    let create = body_of(entry(&catalogue, "createItem")).expect("a body");
    assert_eq!(
        (&create["required"], &create["path"]),
        (&json!(true), &json!(""))
    );
    let zeta = json!({ "name": "zeta", "in": "body", "path": "zeta", "type": "string", "required": true,
        "minLength": 2, "maxLength": 9, "pattern": "^[a-z]+$", "example": "abc", "description": "The name" });
    assert_eq!(at(create, &["zeta"]), &zeta);
    let colour = json!({ "name": "colour", "in": "body", "path": "colour", "type": "string", "required": false,
        "nullable": true, "default": "blue", "enum": [{ "value": "red" }, { "value": "blue" }] });
    assert_eq!(at(create, &["colour"]), &colour);
    let amount = at(create, &["amount"]);
    let bounds = (
        &amount["exclusiveMinimum"],
        amount.get("minimum"),
        &amount["maximum"],
        &amount["multipleOf"],
    );
    assert_eq!(bounds, (&json!(0), None, &json!(10), &json!(0.5)));
    let count = at(create, &["lines", "[]", "count"]);
    assert_eq!(
        (&count["path"], &count["required"]),
        (&json!("lines[].count"), &json!(true))
    );
    assert_eq!(at(create, &["lines"])["minItems"], 1);
    assert_eq!(at(create, &["secret"])["format"], "password");
}

#[test]
fn all_of_around_one_reference_is_that_schema_described_from_outside() {
    let catalogue = read(SERVICE);
    let size = at(body_of(entry(&catalogue, "createItem")).unwrap(), &["size"]);
    assert_eq!(
        (&size["description"], &size["required"]),
        (&json!("How large it is"), &json!(true))
    );
    assert_eq!(names(size), ["width", "height"]);
    let part = body(
        "3.0.0",
        r##"{ allOf: [{ $ref: "#/components/schemas/Text" }, { default: bb }], minLength: 3 }"##,
    );
    assert_eq!(
        (&part["type"], &part["default"]),
        (&json!("string"), &json!("bb"))
    );
    assert_eq!(
        (&part["minLength"], &part["description"]),
        (&json!(3), &json!("inner"))
    );
    // OpenAPI 3.1 lets a reference have neighbours; 3.0 ignores them.
    let beside = r##"{ $ref: "#/components/schemas/Text", description: outer }"##;
    assert_eq!(body("3.1.0", beside)["description"], "outer");
    assert_eq!(body("3.0.0", beside)["description"], "inner");
}

#[test]
fn all_of_several_objects_is_one_object() {
    let two = r##"{ allOf: [{ $ref: "#/components/schemas/B" }, { $ref: "#/components/schemas/A" }, { required: [a] }],
        properties: { own: { type: boolean } } }"##;
    let merged = body("3.0.0", two);
    assert_eq!(names(&merged), ["b", "a", "y", "x", "own"]);
    let required = ["b", "a", "y", "x", "own"].map(|name| at(&merged, &[name])["required"] == true);
    assert_eq!(required, [false, true, false, true, false]);
    // `B` holds an `A` of its own, which is no `A` within itself.
    assert_eq!(names(at(&merged, &["b"])), ["y", "x"]);
    let first = r##"{ properties: { own: { type: boolean } }, allOf: [{ $ref: "#/components/schemas/A" }] }"##;
    assert_eq!(names(&body("3.0.0", first)), ["own", "y", "x"]);
    let differs = r##"{ allOf: [{ $ref: "#/components/schemas/A" }, { properties: { x: { type: string } } }] }"##;
    let differs = body("3.0.0", differs);
    assert_eq!(
        at(&differs, &["x"])["reason"],
        "two parts of 'allOf' describe it differently"
    );
    assert_eq!(at(&differs, &["y"])["type"], "string");
}

#[test]
fn what_a_form_cannot_show_is_raw_with_its_reason() {
    let object = r#"{ type: object, properties: { a: { type: string } }, "#;
    for (schema, reason) in [
        ("{ oneOf: [{ type: string }] }", "'oneOf'"),
        ("{ anyOf: [{ type: string }] }", "'anyOf'"),
        ("{ type: string, not: { enum: [a] } }", "'not'"),
        (
            &format!("{object} discriminator: {{ propertyName: a }} }}"),
            "'discriminator'",
        ),
        (
            &format!("{object} additionalProperties: {{ type: string }} }}"),
            "'additionalProperties' with a schema",
        ),
        (
            &format!("{object} patternProperties: {{ ^x: {{}} }} }}"),
            "'patternProperties'",
        ),
        (&format!("{object} required: [b] }}"), "requires 'b'"),
        ("{ type: object }", "names no properties"),
        ("{ type: array }", "does not describe the items"),
        ("{ type: [string, integer] }", "several types"),
        (
            "{ type: text }",
            "names a type that JSON Schema does not have",
        ),
        ("{ description: anything }", "names no type"),
        (
            "{ allOf: [{ type: object, properties: { a: {} } }, { type: string }] }",
            "not all objects",
        ),
        (
            r##"{ allOf: [{ $ref: "#/components/schemas/A" }, { properties: { z: {} }, additionalProperties: false }] }"##,
            "rules out",
        ),
        (
            r##"{ allOf: [{ $ref: "#/components/schemas/Text" }], pattern: a, type: integer }"##,
            "different 'type'",
        ),
        (
            r#"{ $ref: "https://service.example/a.json" }"#,
            "a remote reference is not followed",
        ),
        (
            r##"{ $ref: "#/components/schemas/None" }"##,
            "a reference to nothing",
        ),
        (r#"{ $ref: "other.yaml" }"#, "no files here"),
    ] {
        let field = body("3.1.0", schema);
        assert_eq!(field["raw"], true, "{schema}: {field}");
        let said = field["reason"].as_str().expect("a reason");
        assert!(said.contains(reason), "{schema}: {said}");
        assert!(field.get("fields").is_none(), "{field}");
        // As a property, it leaves its neighbours alone.
        let inside = format!(
            "{{ type: object, properties: {{ odd: {schema}, plain: {{ type: string }} }} }}"
        );
        let inside = body("3.1.0", &inside);
        assert_eq!(at(&inside, &["odd"])["raw"], true, "{schema}");
        assert_eq!(at(&inside, &["plain"])["type"], "string");
    }
    let xml = read(
        "openapi: 3.0.0\npaths: { /a: { post: { requestBody: { content: { application/xml: {} } } } } }",
    );
    assert_eq!(
        body_of(&xml["entries"][0]).unwrap()["reason"],
        "the content is not JSON: application/xml"
    );
}

#[test]
fn a_recursive_schema_is_cut_with_a_marker() {
    let tree = body("3.0.0", r##"{ $ref: "#/components/schemas/Tree" }"##);
    assert_eq!(names(&tree), ["label", "children"]);
    let child = at(&tree, &["children", "[]"]);
    assert_eq!(
        (&child["raw"], &child["recursive"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(
        child["reason"],
        "it holds itself (#/components/schemas/Tree)"
    );
}

#[test]
fn a_body_built_from_the_catalogue_is_valid_for_the_schema() {
    // A read-only field that is required is required in answers only, which JSON Schema does not know.
    let text = SERVICE.replace("[zeta, size, id]", "[zeta, size]");
    // The validator does not know OpenAPI 3.0's boolean form of it.
    let text = text.replace("exclusiveMinimum: true, ", "");
    let contract = ApiContract::parse(&text, "service.yaml").expect("a contract");
    let mut validator = SchemaValidator::new();
    let id = prepare(&contract, &mut validator).expect("prepared");
    let catalogue = read(&text);
    let create = entry(&catalogue, "createItem");
    let schema = contract
        .operation("POST", "/items")
        .and_then(|o| o.request.clone());
    let schema = schema.expect("a schema");
    let mut violations = |body: &Json| {
        let body = decode_json(body.to_string().as_bytes()).expect("JSON");
        check(
            &body,
            &schema,
            "body",
            &contract,
            id.as_deref(),
            &mut validator,
        )
        .expect("checked")
    };
    for optional in [true, false] {
        let mut field = body_of(create).expect("a body").clone();
        // The one pattern: its example stands for what a user would write.
        field["fields"][0]["default"] = field["fields"][0]["example"].clone();
        let built = value(&field, Build { optional, form: 0 }).expect("a body");
        assert_eq!(violations(&built), Vec::<String>::new(), "{built}");
        assert_eq!(built.get("lines").is_some(), optional);
    }
    assert!(
        !violations(&json!({ "zeta": "abc" })).is_empty(),
        "the check can fail"
    );
}
