// Copyright (c) 2026 the Sarita project authors

//! What a schema comes to once its references are followed and its `allOf` is taken together, without the fields
//! inside it.

use std::collections::BTreeSet;

use super::super::budget::TOO_LARGE;
use super::Reader;
use super::documents::MAX_CHAIN;
use super::merge::together;
use crate::contract::ordered::Node;

/// Keywords that only describe a value.
const ANNOTATIONS: [&str; 13] = [
    "title",
    "description",
    "default",
    "example",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
    "nullable",
    "xml",
    "externalDocs",
    "$comment",
    "$id",
];

/// Constructs that a form cannot show.
const NOT_SHOWN: [&str; 19] = [
    "oneOf",
    "anyOf",
    "not",
    "discriminator",
    "patternProperties",
    "if",
    "then",
    "else",
    "dependentSchemas",
    "dependentRequired",
    "dependencies",
    "propertyNames",
    "unevaluatedProperties",
    "unevaluatedItems",
    "additionalItems",
    "prefixItems",
    "contains",
    "$dynamicRef",
    "$recursiveRef",
];

/// A schema's keywords, and the references that led to them.
#[derive(Debug, Clone)]
pub(super) struct Layer {
    pub(super) node: Node,
    pub(super) chain: Vec<String>,
}

/// A property of an object.
#[derive(Debug, Clone)]
pub(super) struct Property {
    pub(super) name: String,
    pub(super) schema: Layer,
    /// Declared differently by two parts of an `allOf`.
    pub(super) twice: bool,
}

/// A schema with its references and `allOf` resolved.
#[derive(Debug, Default)]
pub(super) struct Shape {
    /// Its keywords; what an earlier layer says of a description or default counts.
    pub(super) layers: Vec<Layer>,
    pub(super) properties: Vec<Property>,
    pub(super) required: BTreeSet<String>,
    /// Whether it describes an object.
    pub(super) object: bool,
    /// Whether other properties are ruled out.
    pub(super) closed: bool,
    pub(super) raw: Option<String>,
    pub(super) recursive: bool,
}

impl Shape {
    pub(super) fn raw(why: impl Into<String>) -> Shape {
        Shape {
            raw: Some(why.into()),
            ..Shape::default()
        }
    }

    /// The value of `key` in the first layer that has it.
    pub(super) fn get(&self, key: &str) -> Option<&Node> {
        self.layers.iter().find_map(|l| l.node.get(key))
    }

    /// The values of `key`, outermost first.
    pub(super) fn all<'s>(&'s self, key: &'s str) -> impl Iterator<Item = &'s Node> {
        self.layers.iter().filter_map(move |l| l.node.get(key))
    }

    /// Whether it only describes a value.
    pub(super) fn describes_only(&self) -> bool {
        self.raw.is_none() && self.layers.iter().all(|l| describes_only(&l.node))
    }
}

/// Whether a schema has only keywords that describe a value.
pub(super) fn describes_only(node: &Node) -> bool {
    let mut names = node.entries().iter().map(|(name, _)| name.as_str());
    names.all(|n| ANNOTATIONS.contains(&n) || n.starts_with("x-") || n == "$ref" || n == "allOf")
}

impl Reader<'_, '_> {
    /// The shape of `schema`, which the references in `chain` led to.
    pub(super) fn shape(&mut self, schema: &Node, chain: &[String], depth: usize) -> Shape {
        let properties = schema.get("properties").map_or(0, |p| p.entries().len());
        let size = schema.entries().len().saturating_add(properties);
        if !self.budget.spend(size.saturating_mul(8)) {
            return Shape::raw(TOO_LARGE);
        }
        if depth > MAX_CHAIN {
            return Shape::raw(format!(
                "references and allOf within each other more than {MAX_CHAIN} levels deep"
            ));
        }
        if !schema.is_mapping() {
            return Shape::raw("the schema is not an object");
        }
        let next = depth.saturating_add(1);
        let mut parts = Vec::new();
        if let Some(reference) = schema.get("$ref") {
            let target = self.referred(reference, chain, next);
            if !self.v31 {
                return target; // OpenAPI 3.0 ignores what stands beside a reference
            }
            parts.push(target);
        }
        for part in schema.get("allOf").map_or(&[][..], Node::items) {
            parts.push(self.shape(part, chain, next));
        }
        let own = own(schema, chain);
        if parts.is_empty() {
            return own;
        }
        together(schema, own, parts)
    }

    fn referred(&mut self, reference: &Node, chain: &[String], depth: usize) -> Shape {
        let Some(name) = reference.text() else {
            return Shape::raw("a $ref that is not text");
        };
        let known = |held: &[String]| held.iter().any(|open| open == name);
        if known(chain) || known(&self.open) {
            return Shape {
                recursive: true,
                ..Shape::raw(format!("it holds itself ({name})"))
            };
        }
        match self.documents.follow(name) {
            Ok(target) => {
                let mut chain = chain.to_vec();
                chain.push(name.to_owned());
                self.shape(&target, &chain, depth)
            }
            Err(why) => {
                let here = self.here.clone();
                self.problem(&why, &here, reference);
                Shape::raw(why)
            }
        }
    }
}

/// The shape of a schema's own keywords.
fn own(schema: &Node, chain: &[String]) -> Shape {
    let layer = |node: &Node| Layer {
        node: node.clone(),
        chain: chain.to_vec(),
    };
    let mut raw = NOT_SHOWN
        .iter()
        .find(|key| schema.get(key).is_some())
        .map(|key| format!("a form cannot show '{key}'"));
    let additional = schema.get("additionalProperties");
    if additional.is_some_and(|a| !a.entries().is_empty()) {
        raw.get_or_insert_with(|| "a form cannot show 'additionalProperties' with a schema".into());
    }
    let properties = schema.get("properties");
    let properties = properties.map_or(&[][..], Node::entries).iter();
    let properties = properties.map(|(name, node)| Property {
        name: name.clone(),
        schema: layer(node),
        twice: false,
    });
    let required = schema.get("required").map_or(&[][..], Node::items).iter();
    let kind = schema.get("type");
    let typed = |node: &Node| node.text() == Some("object");
    Shape {
        layers: vec![layer(schema)],
        properties: properties.collect(),
        required: required
            .filter_map(|name| name.text().map(str::to_owned))
            .collect(),
        object: kind.is_some_and(|k| typed(k) || k.items().iter().any(typed))
            || (kind.is_none()
                && ["properties", "required"]
                    .iter()
                    .any(|k| schema.get(k).is_some())),
        closed: additional.is_some_and(|a| a.is(false)),
        raw,
        recursive: false,
    }
}
