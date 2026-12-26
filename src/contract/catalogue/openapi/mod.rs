// Copyright (c) 2026 the Sarita project authors

//! An OpenAPI 3.0 or 3.1 document's operations as catalogue entries.

mod documents;
mod merge;
mod operation;
mod schema;
mod shape;
mod values;

use std::collections::BTreeSet;

use super::budget::Budget;
use super::error::{CatalogueError, Problem};
use super::{
    Catalogue, FileReader, MAX_CATALOGUE_BYTES, MAX_ENTRIES, MAX_PROBLEMS, matches, shortened,
    too_many_bytes,
};
use crate::contract::ordered::{Node, parse_nodes};
use crate::value::{Value, real_text};
use documents::Documents;

/// The operations a path item can have.
const METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "patch", "head", "options", "trace",
];
/// The most operations looked at, and the most tags of one.
const MAX_OPERATIONS: usize = 20_000;
const MAX_TAGS: usize = 100;

/// The state of reading one document.
struct Reader<'f, 'r> {
    documents: Documents<'f, 'r>,
    budget: Budget,
    problems: Vec<Problem>,
    /// OpenAPI 3.1: keywords beside a `$ref` count.
    v31: bool,
    /// Whether a request is read (read-only fields are not offered) or an answer (write-only ones are not).
    request: bool,
    /// The references whose fields are being read, outermost first.
    open: Vec<String>,
    /// The JSON pointer to the operation that is being read.
    here: String,
}

/// An operation that has not been read yet.
struct Listed {
    id: String,
    method: String,
    path: String,
    tags: Vec<String>,
    summary: Option<String>,
    /// The JSON pointer to it.
    at: String,
    item: Node,
    operation: Node,
}

pub(super) fn read(
    name: &str,
    text: &str,
    filter: Option<&str>,
    files: &mut FileReader<'_>,
) -> Result<Catalogue, CatalogueError> {
    if text.len() > MAX_CATALOGUE_BYTES {
        return Err(CatalogueError::TooLarge {
            file: name.to_owned(),
            why: too_many_bytes(),
        });
    }
    let root = parse_nodes(text).map_err(|error| CatalogueError::Unreadable {
        file: name.to_owned(),
        why: error.to_string(),
        place: (error.line > 0).then_some((error.line, error.column)),
    })?;
    let not = |found: String| CatalogueError::NotOpenApi {
        file: name.to_owned(),
        found,
    };
    let root = root
        .filter(Node::is_mapping)
        .ok_or_else(|| not("no JSON or YAML object".to_owned()))?;
    let version = version(&root).map_err(not)?;
    let info = |key| root.get("info").and_then(|info| info.get(key));
    let mut catalogue = Catalogue {
        kind: "openapi",
        name: name.to_owned(),
        title: info("title")
            .and_then(shown)
            .unwrap_or_else(|| name.to_owned()),
        version: info("version").and_then(shown),
        ..Catalogue::default()
    };
    let mut reader = Reader {
        documents: Documents::new(root.clone(), files, text.len()),
        budget: Budget::new(),
        problems: Vec::new(),
        v31: version.starts_with("3.1"),
        request: true,
        open: Vec::new(),
        here: String::new(),
    };
    let mut listed = reader.operations(&root);
    listed.retain(|o| {
        let texts = [Some(&o.id), Some(&o.path), o.summary.as_ref()];
        let texts = texts.into_iter().flatten().chain(&o.tags);
        matches(filter, texts.map(String::as_str))
    });
    catalogue.tags = grouped(&root, &mut listed);
    catalogue.total = listed.len();
    for operation in listed.iter().take(MAX_ENTRIES) {
        if !reader.budget.next_entry() {
            break;
        }
        catalogue.entries.push(reader.entry(operation));
    }
    catalogue.problems = reader.problems;
    Ok(catalogue)
}

/// `3.0.3`, …; what the document is instead when it is another format or version.
fn version(root: &Node) -> Result<String, String> {
    let of = |key| root.get(key).and_then(shown);
    if let Some(version) = of("swagger") {
        return Err(format!("Swagger {version}"));
    }
    if let Some(version) = of("asyncapi") {
        return Err(format!("AsyncAPI {version}"));
    }
    match of("openapi") {
        Some(v)
            if ["3.0", "3.1"]
                .iter()
                .any(|k| v == *k || v.starts_with(&format!("{k}."))) =>
        {
            Ok(v)
        }
        Some(other) => Err(format!("OpenAPI {other}")),
        None => Err("no OpenAPI document (it has no 'openapi' version)".to_owned()),
    }
}

/// A scalar as text (`version: 1.0` is a number in YAML).
fn shown(node: &Node) -> Option<String> {
    match node.scalar()? {
        Value::String(text) => Some(shortened(text)),
        Value::Integer(whole) => Some(whole.to_string()),
        Value::Real(real) if real.fract() == 0.0 => Some(format!("{real:.1}")),
        Value::Real(real) => Some(real_text(*real)),
        _ => None,
    }
}

/// Sorts `listed` by first tag, untagged last: the document's `tags` first, then the others as they appear. Returns
/// the tags with an operation, with their descriptions.
fn grouped(root: &Node, listed: &mut [Listed]) -> Vec<(String, Option<String>)> {
    let mut ranks = std::collections::BTreeMap::new();
    let mut tags = Vec::new();
    let declared = root.get("tags").map_or(&[][..], Node::items).iter();
    let declared = declared.filter_map(|tag| {
        let description = tag.get("description").and_then(shown);
        Some((tag.get("name").and_then(shown)?, description))
    });
    let used: BTreeSet<&String> = listed.iter().filter_map(|o| o.tags.first()).collect();
    let appearing = listed.iter().filter_map(|o| o.tags.first());
    for (tag, description) in declared.chain(appearing.map(|tag| (tag.clone(), None))) {
        if used.contains(&tag) && !ranks.contains_key(&tag) {
            ranks.insert(tag.clone(), ranks.len());
            tags.push((tag, description));
        }
    }
    let rank = |o: &Listed| {
        let tag = o.tags.first().and_then(|tag| ranks.get(tag));
        tag.copied().unwrap_or(usize::MAX)
    };
    listed.sort_by_key(rank);
    tags
}

impl Reader<'_, '_> {
    /// Every operation, in file order.
    fn operations(&mut self, root: &Node) -> Vec<Listed> {
        let mut listed = Vec::new();
        let mut ids = BTreeSet::new();
        if let Some(hooks) = root.get("webhooks") {
            self.problem("webhooks are not listed", "/webhooks", hooks);
        }
        let Some(paths) = root.get("paths") else {
            return listed;
        };
        if !paths.is_mapping() {
            self.problem("'paths' is not an object", "/paths", paths);
        }
        for (path, item) in paths.entries() {
            if path.starts_with("x-") {
                continue;
            }
            let at = format!("/paths/{}", escaped(path));
            let Some(item) = self.followed(item, &at) else {
                continue;
            };
            if !item.is_mapping() {
                self.problem("a path item is not an object", &at, &item);
            }
            for (method, operation) in item.entries() {
                if !METHODS.contains(&method.as_str()) {
                    continue;
                }
                let at = format!("{at}/{method}");
                if !operation.is_mapping() {
                    self.problem("an operation is not an object", &at, operation);
                    continue;
                }
                if listed.len() >= MAX_OPERATIONS {
                    let why = format!("only the first {MAX_OPERATIONS} operations are read");
                    self.problem(&why, "/paths", paths);
                    return listed;
                }
                let method = method.to_uppercase();
                let id = self.identifier(operation, &format!("{method} {path}"), &at, &mut ids);
                let tags = operation.get("tags").map_or(&[][..], Node::items);
                listed.push(Listed {
                    id,
                    method,
                    path: path.clone(),
                    tags: tags.iter().take(MAX_TAGS).filter_map(shown).collect(),
                    summary: operation.get("summary").and_then(shown),
                    at,
                    item: item.clone(),
                    operation: operation.clone(),
                });
            }
        }
        listed
    }

    /// The `operationId`, or `fallback` without one or when another operation has it.
    fn identifier(
        &mut self,
        operation: &Node,
        fallback: &str,
        at: &str,
        ids: &mut BTreeSet<String>,
    ) -> String {
        let own = operation.get("operationId");
        if let Some(id) = own.and_then(shown).filter(|id| !id.is_empty()) {
            if ids.insert(id.clone()) {
                return id;
            }
            let message = format!("the operationId '{id}' is used twice");
            self.problem(&message, &format!("{at}/operationId"), operation);
        }
        let mut id = fallback.to_owned();
        while !ids.insert(id.clone()) {
            id.push('\'');
        }
        id
    }

    /// `node`, or what its `$ref` leads to; a problem when it leads nowhere.
    fn followed(&mut self, node: &Node, at: &str) -> Option<Node> {
        let mut node = node.clone();
        for _ in 0..documents::MAX_CHAIN {
            let Some(reference) = node.get("$ref").and_then(Node::text) else {
                return Some(node);
            };
            match self.documents.follow(reference) {
                Ok(target) => node = target,
                Err(why) => {
                    self.problem(&why, at, &node);
                    return None;
                }
            }
        }
        self.problem("a reference that leads back to itself", at, &node);
        None
    }

    /// Notes a problem at the JSON pointer `at`; `node` gives the line.
    fn problem(&mut self, message: &str, at: &str, node: &Node) {
        let place = (node.line > 0).then_some((node.line, node.column));
        let problem = Problem {
            message: message.to_owned(),
            at: at.to_owned(),
            place,
        };
        if self.problems.len() < MAX_PROBLEMS && !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }
}

/// A name as a part of a JSON pointer.
fn escaped(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}
