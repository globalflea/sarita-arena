// Copyright (c) 2026 the Sarita project authors

//! A schema as a field, with the fields inside it.

use std::collections::BTreeSet;

use serde_json::json;

use super::super::MAX_FIELD_DEPTH;
use super::super::budget::TOO_LARGE;
use super::super::field::{Field, Place, inside};
use super::Reader;
use super::shape::{Layer, Shape};
use super::values::{bounds, describe, kind_of, weight};
use crate::contract::ordered::Node;

/// The types a schema can name, `null` aside.
const TYPES: [&str; 6] = ["string", "integer", "number", "boolean", "object", "array"];
/// Where a field is.
#[derive(Clone, Copy)]
pub(super) struct At<'a> {
    pub(super) name: Option<&'a str>,
    pub(super) place: Place,
    pub(super) path: &'a str,
    pub(super) depth: usize,
}

impl Reader<'_, '_> {
    /// The field at `at` that `schema` describes. It is not `required`; its holder says so.
    pub(super) fn field(&mut self, schema: &Layer, at: At<'_>) -> Field {
        let shape = self.shape(&schema.node, &schema.chain, 0);
        let mut field = Field {
            name: at.name.map(str::to_owned),
            place: at.place,
            path: at.path.to_owned(),
            recursive: shape.recursive,
            ..Field::default()
        };
        self.kind(&shape, &mut field);
        describe(&shape, &mut field);
        bounds(&shape, &mut field);
        if let Some(why) = &shape.raw {
            field.raw = Some(why.clone());
        }
        if !self.budget.spend(weight(&field)) {
            field.mark_raw(TOO_LARGE);
        }
        if field.raw.is_none() {
            match field.kind.as_str() {
                "object" => self.properties(&shape, &mut field, at),
                "array" => self.item(&shape, &mut field, at),
                _ => {}
            }
        }
        if field.raw.is_some() {
            field.fields.clear();
            field.item = None;
        }
        field
    }

    /// The type: the one stated, or the one that the other keywords and the values allow.
    fn kind(&mut self, shape: &Shape, field: &mut Field) {
        field.kind = "any".to_owned();
        let Some(stated) = shape.get("type") else {
            let values = shape.get("enum").map_or(&[][..], Node::items).iter();
            let mut kinds = values.chain(shape.get("const")).map(kind_of);
            let first = kinds.next();
            if shape.object {
                field.kind = "object".to_owned();
            } else if shape.get("items").is_some() {
                field.kind = "array".to_owned();
            } else if let Some(kind) = first.filter(|first| kinds.all(|kind| kind == *first)) {
                field.kind = kind.to_owned();
            } else {
                field.raw = Some("the schema names no type".to_owned());
            }
            return;
        };
        let same = |other: &Node| other.to_value() == stated.to_value();
        if !shape.all("type").all(same) {
            field.raw = Some("two parts of the schema state a different 'type'".to_owned());
            return;
        }
        let mut kinds: Vec<&str> = stated.items().iter().filter_map(Node::text).collect();
        kinds.extend(stated.text());
        if kinds.contains(&"null") {
            field.put("nullable", true);
            kinds.retain(|kind| *kind != "null");
        }
        match kinds.as_slice() {
            [one] if TYPES.contains(one) => field.kind = (*one).to_owned(),
            [_, _, ..] => {
                field.kind = kinds.join("|");
                field.raw = Some("a form cannot show several types".to_owned());
            }
            _ => {
                let why = "the schema names a type that JSON Schema does not have, or only null";
                let here = format!("{} ({})", self.here, field.path);
                self.problem(why, &here, stated);
                field.raw = Some(why.to_owned());
            }
        }
    }

    fn properties(&mut self, shape: &Shape, field: &mut Field, at: At<'_>) {
        if shape.properties.is_empty() && !shape.closed {
            field.mark_raw("the specification names no properties of this object");
            return;
        }
        let names: BTreeSet<&String> = shape.properties.iter().map(|p| &p.name).collect();
        if let Some(name) = shape.required.iter().find(|name| !names.contains(name)) {
            field.mark_raw(format!(
                "it requires '{name}', which the specification does not describe"
            ));
            return;
        }
        if at.depth >= MAX_FIELD_DEPTH {
            field.mark_raw(too_deep());
            return;
        }
        for property in &shape.properties {
            let path = inside(at.path, &property.name);
            let at = At {
                name: Some(&property.name),
                path: &path,
                depth: at.depth.saturating_add(1),
                ..at
            };
            let mut inner = self.within(&property.schema, at);
            inner.required = shape.required.contains(&property.name);
            if property.twice {
                inner.mark_raw("two parts of 'allOf' describe it differently");
            }
            let hidden = if self.request {
                "readOnly"
            } else {
                "writeOnly"
            };
            if inner.detail(hidden) != Some(&json!(true)) {
                field.fields.push(inner);
            }
            if !self.budget.spend(path.len()) {
                field.mark_raw(TOO_LARGE);
                return;
            }
        }
    }

    fn item(&mut self, shape: &Shape, field: &mut Field, at: At<'_>) {
        let holder = shape.layers.iter().find(|l| l.node.get("items").is_some());
        let items = holder.and_then(|l| l.node.get("items").map(|items| (l, items)));
        let Some((holder, items)) = items else {
            field.mark_raw("the specification does not describe the items of this array");
            return;
        };
        if at.depth >= MAX_FIELD_DEPTH {
            field.mark_raw(too_deep());
            return;
        }
        let schema = Layer {
            node: items.clone(),
            chain: holder.chain.clone(),
        };
        let at = At {
            name: None,
            path: &format!("{}[]", at.path),
            depth: at.depth.saturating_add(1),
            ..at
        };
        field.item = Some(Box::new(self.within(&schema, at)));
    }

    /// A field inside another: the references that led to its holder are open while it is read.
    fn within(&mut self, schema: &Layer, at: At<'_>) -> Field {
        let before = self.open.len();
        self.open.extend(schema.chain.iter().cloned());
        let inner = Layer {
            node: schema.node.clone(),
            chain: Vec::new(),
        };
        let field = self.field(&inner, at);
        self.open.truncate(before);
        field
    }
}

fn too_deep() -> String {
    format!("nested more than {MAX_FIELD_DEPTH} levels deep")
}
