// Copyright (c) 2026 the Sarita project authors

//! A JSON or YAML document with its keys in file order and the place of each value: what the catalogue reads. (The
//! contract reader's [`Value`] sorts keys.) A clone shares the parts, so walking a document copies nothing.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use serde::de::{
    self, Deserialize, DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess,
    Visitor,
};
use serde_json::Value as Json;

use super::spec::to_json;
use super::yaml::{MAX_YAML_VALUES, YamlError, parse_yaml_nodes};
use crate::value::{Object, Value};

/// A value of a document.
#[derive(Debug, Clone)]
pub(crate) struct Node {
    kind: Rc<Kind>,
    /// From 1; 0 when the parser does not say (JSON).
    pub(crate) line: usize,
    /// From 1; 0 when unknown.
    pub(crate) column: usize,
}

/// What a [`Node`] is.
#[derive(Debug)]
pub(crate) enum Kind {
    /// Text, a number, a boolean or null.
    Scalar(Value),
    /// A list.
    Sequence(Vec<Node>),
    /// Names and values, in file order, each name once.
    Mapping(Vec<(String, Node)>),
}

impl Node {
    pub(crate) fn new(kind: Kind, line: usize, column: usize) -> Node {
        Node {
            kind: Rc::new(kind),
            line,
            column,
        }
    }

    /// The value of `key`, when this is a mapping that has it.
    pub(crate) fn get(&self, key: &str) -> Option<&Node> {
        self.entries()
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, node)| node)
    }

    /// The entries of a mapping (none for anything else).
    pub(crate) fn entries(&self) -> &[(String, Node)] {
        match &*self.kind {
            Kind::Mapping(entries) => entries,
            _ => &[],
        }
    }

    /// The items of a list (none for anything else).
    pub(crate) fn items(&self) -> &[Node] {
        match &*self.kind {
            Kind::Sequence(items) => items,
            _ => &[],
        }
    }

    pub(crate) fn is_mapping(&self) -> bool {
        matches!(&*self.kind, Kind::Mapping(_))
    }

    pub(crate) fn is_sequence(&self) -> bool {
        matches!(&*self.kind, Kind::Sequence(_))
    }

    /// The scalar, if it is one.
    pub(crate) fn scalar(&self) -> Option<&Value> {
        match &*self.kind {
            Kind::Scalar(value) => Some(value),
            _ => None,
        }
    }

    /// The text of a string.
    pub(crate) fn text(&self) -> Option<&str> {
        self.scalar().and_then(Value::as_str)
    }

    /// Whether it is the boolean `value`.
    pub(crate) fn is(&self, value: bool) -> bool {
        matches!(self.scalar(), Some(Value::Boolean(b)) if *b == value)
    }

    /// As a value: names sorted, places gone.
    pub(crate) fn to_value(&self) -> Value {
        match &*self.kind {
            Kind::Scalar(value) => value.clone(),
            Kind::Sequence(items) => Value::Array(items.iter().map(Node::to_value).collect()),
            Kind::Mapping(entries) => Value::Object(
                entries
                    .iter()
                    .map(|(key, node)| (key.clone(), node.to_value()))
                    .collect::<Object>(),
            ),
        }
    }

    /// As JSON, unless it is larger than about `limit` bytes.
    pub(crate) fn to_json_within(&self, limit: usize) -> Option<Json> {
        self.weigh(limit).map(|_| to_json(&self.to_value()))
    }

    /// What is left of `limit` bytes after this value; `None` when it does not fit. Stops as soon as it does not.
    fn weigh(&self, limit: usize) -> Option<usize> {
        let left = limit.checked_sub(8)?;
        match &*self.kind {
            Kind::Scalar(Value::String(text)) => left.checked_sub(text.len()),
            Kind::Scalar(_) => Some(left),
            Kind::Sequence(items) => items.iter().try_fold(left, |left, item| item.weigh(left)),
            Kind::Mapping(entries) => entries.iter().try_fold(left, |left, (key, item)| {
                item.weigh(left.checked_sub(key.len())?)
            }),
        }
    }
}

/// Reads `text`: JSON when it starts with `{`, otherwise YAML; `None` when it holds no document. At most
/// [`MAX_YAML_VALUES`] values, nested at most 128 levels deep. In JSON the first of two equal names counts, in YAML
/// the last, as for contracts.
pub(crate) fn parse_nodes(text: &str) -> Result<Option<Node>, YamlError> {
    if !text.trim_start().starts_with('{') {
        return parse_yaml_nodes(text);
    }
    let failed = |error: serde_json::Error| {
        let message = error.to_string();
        let end = message.rfind(" at line ").unwrap_or(message.len());
        YamlError {
            line: error.line(),
            column: error.column(),
            message: message.get(..end).unwrap_or(&message).to_owned(),
        }
    };
    let left = Cell::new(MAX_YAML_VALUES);
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let node = JsonReader(&left)
        .deserialize(&mut deserializer)
        .map_err(failed)?;
    deserializer.end().map_err(failed)?;
    Ok(Some(node))
}

/// Reads one JSON value; the cell counts how many more may follow.
#[derive(Clone, Copy)]
struct JsonReader<'c>(&'c Cell<usize>);

impl<'de> DeserializeSeed<'de> for JsonReader<'_> {
    type Value = Node;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Node, D::Error> {
        let left = self.0.get().checked_sub(1);
        self.0.set(
            left.ok_or_else(|| de::Error::custom(format!("more than {MAX_YAML_VALUES} values")))?,
        );
        deserializer.deserialize_any(self)
    }
}

/// A scalar, typed as every JSON value of the tool is.
fn scalar<'de, E: de::Error>(value: impl IntoDeserializer<'de, E>) -> Result<Node, E> {
    let value = Value::deserialize(value.into_deserializer())?;
    Ok(Node::new(Kind::Scalar(value), 0, 0))
}

impl<'de> Visitor<'de> for JsonReader<'_> {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Node, E> {
        Ok(Node::new(Kind::Scalar(Value::Null), 0, 0))
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Node, E> {
        scalar(v)
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Node, E> {
        scalar(v)
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Node, E> {
        scalar(v)
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Node, E> {
        scalar(v)
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Node, E> {
        scalar(v)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(self)? {
            items.push(item);
        }
        Ok(Node::new(Kind::Sequence(items), 0, 0))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let (mut entries, mut names) = (Vec::new(), BTreeSet::new());
        while let Some(key) = map.next_key::<String>()? {
            let item = map.next_value_seed(self)?;
            if names.insert(key.clone()) {
                entries.push((key, item));
            }
        }
        Ok(Node::new(Kind::Mapping(entries), 0, 0))
    }
}
