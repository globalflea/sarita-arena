// Copyright (c) 2026 the Sarita project authors

//! YAML to [`Value`], or to nodes that keep the order of keys ([`parse_yaml_nodes`]), with `saphyr-parser`'s event stream, typed as Swift types scalars (`yaml_scalar`). Untrusted
//! documents cannot blow up: nesting is limited, and so is the number of values an alias may expand to (an alias
//! bomb is an error, not gigabytes of copies).

use std::collections::BTreeMap;

use saphyr_parser::{Event, Parser, ScalarStyle, Tag};

use super::ordered::{Kind, Node};
use super::yaml_scalar::{Style, scalar};
use crate::value::Value;

/// The deepest nesting of a document.
pub const MAX_YAML_DEPTH: usize = 128;
/// The most values a document may hold once its aliases are expanded.
pub const MAX_YAML_VALUES: usize = 1_000_000;

/// A YAML document that cannot be read: line and column (from 1) and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    /// The line, from 1 (0 when unknown).
    pub line: usize,
    /// The column, from 1 (0 when unknown).
    pub column: usize,
    /// What is wrong.
    pub message: String,
}

impl std::fmt::Display for YamlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "line {} column {}: {}",
            self.line, self.column, self.message
        )
    }
}

/// A container being filled; `key` is the pending key of a mapping (`None`: the next node is a key).
enum Frame {
    Sequence {
        items: Vec<Node>,
        anchor: usize,
        at: (usize, usize),
    },
    Mapping {
        fields: Vec<(String, Node)>,
        /// Where each key is in `fields`.
        places: BTreeMap<String, usize>,
        key: Option<String>,
        anchor: usize,
        at: (usize, usize),
    },
}

/// The first document of `text` (`None`: the stream holds no document). A second document is an error, as in
/// Swift (Yams' `compose`).
pub fn parse_yaml(text: &str) -> Result<Option<Value>, YamlError> {
    Ok(parse_yaml_nodes(text)?.map(|node| node.to_value()))
}

/// As [`parse_yaml`], with the keys in file order and the place of every value.
pub(crate) fn parse_yaml_nodes(text: &str) -> Result<Option<Node>, YamlError> {
    let mut builder = Builder::default();
    let mut documents = 0usize;
    for item in Parser::new_from_str(text) {
        let (event, span) = item.map_err(|e| YamlError {
            line: e.marker().line(),
            column: e.marker().col().saturating_add(1),
            message: e.info().to_owned(),
        })?;
        let at = |message: String| YamlError {
            line: span.start.line(),
            column: span.start.col().saturating_add(1),
            message,
        };
        let place = (span.start.line(), span.start.col().saturating_add(1));
        match event {
            Event::DocumentStart(_) => {
                documents = documents.saturating_add(1);
                if documents > 1 {
                    return Err(at("expected a single document in the stream".into()));
                }
            }
            Event::Scalar(text, style, anchor, tag) => {
                let raw = text.into_owned();
                let style = match style {
                    ScalarStyle::Plain => Style::Plain,
                    _ => Style::Other,
                };
                let value = scalar(&raw, style, tag.as_deref().map(core_suffix));
                let node = Node::new(Kind::Scalar(value), place.0, place.1);
                builder.node(node, Some(raw), 1, anchor).map_err(at)?;
            }
            Event::Alias(id) => {
                let (value, raw, count) = builder
                    .anchors
                    .get(&id)
                    .cloned()
                    .ok_or_else(|| at("found undefined alias".into()))?;
                builder.node(value, raw, count, 0).map_err(at)?;
            }
            Event::SequenceStart(anchor, _) => builder
                .open(Frame::Sequence {
                    items: Vec::new(),
                    anchor,
                    at: place,
                })
                .map_err(at)?,
            Event::MappingStart(anchor, _) => builder
                .open(Frame::Mapping {
                    fields: Vec::new(),
                    places: BTreeMap::new(),
                    key: None,
                    anchor,
                    at: place,
                })
                .map_err(at)?,
            Event::SequenceEnd | Event::MappingEnd => builder.close().map_err(at)?,
            Event::StreamStart | Event::StreamEnd | Event::DocumentEnd | Event::Nothing => {}
        }
    }
    Ok(builder.root)
}

/// `Some(suffix)` of a core-schema tag (`!!int` → `int`), `None` for any other tag.
fn core_suffix(tag: &Tag) -> Option<&str> {
    tag.is_yaml_core_schema().then_some(tag.suffix.as_str())
}

#[derive(Default)]
struct Builder {
    stack: Vec<(Frame, usize)>,
    root: Option<Node>,
    /// Anchor id → value, its scalar text (for keys) and how many values it holds.
    anchors: BTreeMap<usize, (Node, Option<String>, usize)>,
    values: usize,
}

impl Builder {
    fn open(&mut self, frame: Frame) -> Result<(), String> {
        if self.stack.len() >= MAX_YAML_DEPTH {
            return Err(format!("nested more than {MAX_YAML_DEPTH} levels deep"));
        }
        self.count(1)?;
        self.stack.push((frame, 1));
        Ok(())
    }

    fn close(&mut self) -> Result<(), String> {
        let Some((frame, count)) = self.stack.pop() else {
            return Ok(());
        };
        let (value, anchor) = match frame {
            Frame::Sequence { items, anchor, at } => {
                (Node::new(Kind::Sequence(items), at.0, at.1), anchor)
            }
            Frame::Mapping {
                fields, anchor, at, ..
            } => (Node::new(Kind::Mapping(fields), at.0, at.1), anchor),
        };
        if anchor != 0 {
            self.anchors.insert(anchor, (value.clone(), None, count));
        }
        // The container itself was counted when it opened.
        self.place(value, None, count)
    }

    /// A finished node (a scalar or an alias) at the current position.
    fn node(
        &mut self,
        value: Node,
        raw: Option<String>,
        count: usize,
        anchor: usize,
    ) -> Result<(), String> {
        self.count(count)?;
        if anchor != 0 {
            self.anchors
                .insert(anchor, (value.clone(), raw.clone(), count));
        }
        self.place(value, raw, count)
    }

    fn count(&mut self, n: usize) -> Result<(), String> {
        self.values = self.values.saturating_add(n);
        if self.values > MAX_YAML_VALUES {
            return Err(format!(
                "more than {MAX_YAML_VALUES} values once aliases are expanded"
            ));
        }
        Ok(())
    }

    /// Puts a finished node in its parent: an item, a key (its scalar text; a container key is `""`, as in
    /// Swift), or the value of the pending key (a repeated key: the last wins).
    fn place(&mut self, value: Node, raw: Option<String>, count: usize) -> Result<(), String> {
        let Some((frame, total)) = self.stack.last_mut() else {
            if self.root.is_none() {
                self.root = Some(value);
            }
            return Ok(());
        };
        *total = total.saturating_add(count);
        match frame {
            Frame::Sequence { items, .. } => items.push(value),
            Frame::Mapping {
                fields,
                places,
                key,
                ..
            } => match key.take() {
                None => *key = Some(raw.unwrap_or_default()),
                Some(name) => match places.get(&name).and_then(|at| fields.get_mut(*at)) {
                    Some(earlier) => earlier.1 = value,
                    None => {
                        places.insert(name.clone(), fields.len());
                        fields.push((name, value));
                    }
                },
            },
        }
        Ok(())
    }
}
