// Copyright (c) 2026 the Sarita project authors

//! A body from the JSON form of a catalogue's fields, as a form would send it: the default, the first of the values, or
//! the least value that the field allows. It knows nothing but what the catalogue says.

#![allow(dead_code)]

use sarita_arena::contract::Catalogue;
use serde_json::{Map, Value as Json, json};

/// A specification with most of what a catalogue reads.
pub const SERVICE: &str = r##"
openapi: 3.0.3
info: { title: Service, version: 1.0 }
tags:
  - { name: write, description: Changes }
  - { name: unused }
  - { name: read }
paths:
  /status:
    get: { responses: { "200": { description: Up } } }
  /items:
    get:
      operationId: listItems
      tags: [read]
      summary: List items
      parameters:
        - { name: zone, in: query, style: form, explode: false, schema: { type: array, items: { type: string } } }
        - { name: X-Trace, in: header, schema: { type: string }, example: t-1 }
        - { name: session, in: cookie, schema: { type: string } }
        - { name: after, in: query, required: true, deprecated: true, description: Where to start, schema: { type: string, format: date } }
      responses:
        default: { $ref: "#/components/responses/Failure" }
        "200":
          description: Items
          content:
            text/csv: {}
            application/json:
              schema: { type: array, items: { $ref: "#/components/schemas/Item" } }
    post:
      operationId: createItem
      tags: [write, other]
      description: Creates one.
      deprecated: true
      requestBody:
        required: true
        content:
          application/xml: {}
          application/json:
            schema: { $ref: "#/components/schemas/Item" }
      responses:
        "201": { description: Created, content: { application/json: { schema: { $ref: "#/components/schemas/Item" } } } }
  /items/{id}:
    parameters:
      - { name: verbose, in: query, schema: { type: string } }
      - { name: id, in: path, schema: { type: integer } }
    delete:
      tags: [other]
      parameters: [{ name: verbose, in: query, schema: { type: boolean } }]
      responses: {}
components:
  responses:
    Failure: { description: Failure, content: { application/problem+json: { schema: { type: object, properties: { why: { type: string } } } } } }
  schemas:
    Item:
      type: object
      required: [zeta, size, id]
      properties:
        zeta: { type: string, minLength: 2, maxLength: 9, pattern: "^[a-z]+$", example: abc, description: The name }
        id: { type: integer, readOnly: true }
        colour: { type: string, enum: [red, blue], default: blue, nullable: true }
        secret: { type: string, writeOnly: true, format: password }
        size:
          description: How large it is
          allOf: [{ $ref: "#/components/schemas/Size" }]
        amount: { type: number, minimum: 0, exclusiveMinimum: true, maximum: 10, multipleOf: 0.5, default: 1 }
        lines: { type: array, minItems: 1, items: { type: object, required: [count], properties: { count: { type: integer, minimum: 1 } } } }
    Size:
      type: object
      description: A size
      required: [width]
      properties: { width: { type: integer, minimum: 3 }, height: { type: integer } }
"##;

/// The catalogue of a specification that refers to no files, as JSON.
pub fn read(text: &str) -> Json {
    let mut none = |_: &str| Err("no files here".to_owned());
    let catalogue = Catalogue::open_api("service.yaml", text, None, &mut none);
    catalogue.expect("a catalogue").to_json()
}

/// The entry with this identifier.
pub fn entry<'j>(catalogue: &'j Json, id: &str) -> &'j Json {
    let entries = catalogue["entries"].as_array().expect("entries");
    let found = entries.iter().find(|entry| entry["id"] == id);
    found.unwrap_or_else(|| panic!("no entry {id}"))
}

/// What a body is built with.
#[derive(Clone, Copy)]
pub struct Build {
    /// Whether optional fields are given.
    pub optional: bool,
    /// Which form of every choice is taken (counted round).
    pub form: usize,
}

/// The body field of an entry's JSON form, if it has one.
pub fn body_of(entry: &Json) -> Option<&Json> {
    let fields = entry["fields"].as_array().expect("fields");
    fields.iter().find(|field| field["in"] == "body")
}

/// The first field of `fields` called `name`, down the names given.
pub fn at<'j>(field: &'j Json, names: &[&str]) -> &'j Json {
    names.iter().fold(field, |field, name| {
        if *name == "[]" {
            return &field["item"];
        }
        let fields = field["fields"].as_array();
        let fields = fields.unwrap_or_else(|| panic!("no fields in {field}"));
        let found = fields.iter().find(|f| f["name"] == *name);
        found.unwrap_or_else(|| panic!("no field {name} in {field}"))
    })
}

/// The names of the fields of an object, in order.
pub fn names(field: &Json) -> Vec<&str> {
    let fields = field["fields"].as_array().expect("fields");
    fields.iter().filter_map(|f| f["name"].as_str()).collect()
}

/// A value for `field`; the reason when it has to be written by hand.
pub fn value(field: &Json, build: Build) -> Result<Json, String> {
    if field["raw"] == true {
        return Err(format!("{}: {}", field["path"], field["reason"]));
    }
    if let Some(default) = field.get("default") {
        return Ok(default.clone());
    }
    if let Some(first) = field["enum"].get(0) {
        return Ok(first["value"].clone());
    }
    let size = |key: &str| field[key].as_u64();
    Ok(match field["type"].as_str().expect("a type") {
        "string" => {
            let length = size("byteLength").or(size("minLength")).unwrap_or(0);
            let class = field["pattern"].as_str().and_then(|p| p.split_once('['));
            let first = class.and_then(|(_, class)| class.trim_start_matches('\\').chars().next());
            json!(first.unwrap_or('a').to_string().repeat(length as usize))
        }
        "integer" | "number" => {
            let bound = |key: &str| field[key].as_f64();
            if bound("minimum").is_some_and(|least| least > 0.0) {
                field["minimum"].clone()
            } else if bound("maximum").is_some_and(|most| most < 0.0) {
                field["maximum"].clone()
            } else {
                json!(0)
            }
        }
        "boolean" => json!(false),
        "array" => {
            let count = size("minItems").or(size("itemsMultipleOf")).unwrap_or(1);
            let items = (0..count.max(1)).map(|_| value(&field["item"], build));
            Json::Array(items.collect::<Result<_, _>>()?)
        }
        "object" => object(field, build)?,
        other => return Err(format!("{}: a {other}", field["path"])),
    })
}

fn object(field: &Json, build: Build) -> Result<Json, String> {
    let (mut out, mut set) = (Map::new(), Map::new());
    for inner in field["fields"].as_array().expect("fields") {
        let name = inner["name"].as_str().expect("a name").to_owned();
        let needed = inner["required"] == true || inner["pairs"] == true;
        if inner.get("derived").is_some() || !(needed || build.optional) {
            continue;
        }
        let forms = inner["choice"]["alternatives"].as_array();
        let given = match forms.filter(|_| inner["raw"] != true) {
            Some(forms) => {
                let form = &forms[build.form % forms.len()];
                let selects = form["set"].as_object();
                set.extend(selects.ok_or("a form that nothing selects")?.clone());
                value(&form["field"], build)
            }
            None => value(inner, build),
        };
        match given {
            Ok(value) => {
                out.insert(name, value);
            }
            Err(_) if !needed => {}
            Err(why) => return Err(why),
        }
    }
    out.extend(set);
    Ok(Json::Object(out))
}
