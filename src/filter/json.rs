// Copyright (c) 2026 the Sarita project authors

//! The syntax tree as JSON, for the web interface (which converts between the typed line and its row builder):
//!
//! - group: `{ "node": "and" | "or" | "not", "children": [ … ] }` (`not` has one child);
//! - condition: `{ "node": "cond", "field": "n" | "time" | "source" | "type" | "class" | "text" | "payload",
//!   "path": [ { "name": "a" } | { "index": 3 } | { "any": true } ], "op": "=" | "!=" | "<" | "<=" | ">" | ">=" |
//!   "contains" | "like" | "in" | "exists" | "=~" | "!~", "value": V }` where `path` is `[]` except for
//!   `payload`, `value` is absent for `exists`, a list of values for `in`, `{ "pattern", "flags" }` for `=~`/`!~`;
//! - value V: `{ "text": "…" }`, `{ "number": "3" }` (as written), `{ "duration": "500ms" }`, `{ "bool": true }`,
//!   `{ "null": true }`.

use serde_json::{Map, Value as Json, json};

use super::ast::{Condition, Expr, Field, Literal, Segment, Test};

/// The tree as JSON (shape above).
pub fn to_json(expr: &Expr) -> Json {
    match expr {
        Expr::And(children) => group("and", children),
        Expr::Or(children) => group("or", children),
        Expr::Not(child) => json!({ "node": "not", "children": [to_json(child)] }),
        Expr::Cond(condition) => condition_json(condition),
    }
}

fn group(node: &str, children: &[Expr]) -> Json {
    json!({ "node": node, "children": children.iter().map(to_json).collect::<Vec<_>>() })
}

fn condition_json(condition: &Condition) -> Json {
    let (field, path) = match &condition.field {
        Field::N => ("n", Vec::new()),
        Field::Time => ("time", Vec::new()),
        Field::Source => ("source", Vec::new()),
        Field::Type => ("type", Vec::new()),
        Field::Class => ("class", Vec::new()),
        Field::Text => ("text", Vec::new()),
        Field::Payload(segments) => ("payload", segments.iter().map(segment_json).collect()),
    };
    let mut object = Map::new();
    object.insert("node".into(), json!("cond"));
    object.insert("field".into(), json!(field));
    object.insert("path".into(), Json::Array(path));
    let (op, value) = match &condition.test {
        Test::Compare(op, literal) => (op.as_str(), Some(literal_json(literal))),
        Test::In(literals) => (
            "in",
            Some(Json::Array(literals.iter().map(literal_json).collect())),
        ),
        Test::Exists => ("exists", None),
        Test::Match { negated, regex } => (
            if *negated { "!~" } else { "=~" },
            Some(json!({ "pattern": regex.pattern, "flags": regex.flags })),
        ),
    };
    object.insert("op".into(), json!(op));
    if let Some(value) = value {
        object.insert("value".into(), value);
    }
    Json::Object(object)
}

fn segment_json(segment: &Segment) -> Json {
    match segment {
        Segment::Name(name) => json!({ "name": name }),
        Segment::Index(index) => json!({ "index": index }),
        Segment::Any => json!({ "any": true }),
    }
}

fn literal_json(literal: &Literal) -> Json {
    match literal {
        Literal::Text(text) => json!({ "text": text }),
        Literal::Number(text) => json!({ "number": text }),
        Literal::Duration(text) => json!({ "duration": text }),
        Literal::Bool(value) => json!({ "bool": value }),
        Literal::Null => json!({ "null": true }),
    }
}
