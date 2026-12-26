// Copyright (c) 2026 the Sarita project authors

//! One operation: its parameters, its body and its answers.

use serde_json::{Map, json};

use super::super::field::{Field, Place};
use super::super::{Answer, Entry, shortened};
use super::schema::At;
use super::shape::Layer;
use super::values::value;
use super::{Listed, Reader, escaped, shown};
use crate::contract::ordered::{Kind, Node};

/// The most parameters of an operation, and of a path item.
const MAX_PARAMETERS: usize = 500;

/// The JSON content that a body is read from, and every content type.
struct Content {
    /// The media type and its entry.
    json: Option<(String, Node)>,
    /// Every media type, JSON first.
    all: Vec<String>,
}

impl Reader<'_, '_> {
    pub(super) fn entry(&mut self, listed: &Listed) -> Entry {
        self.here = listed.at.clone();
        let operation = &listed.operation;
        let mut details = Map::new();
        details.insert("method".to_owned(), json!(listed.method));
        details.insert("path".to_owned(), json!(listed.path));
        if let Some(summary) = &listed.summary {
            details.insert("summary".to_owned(), json!(summary));
        }
        if let Some(text) = operation.get("description").and_then(shown) {
            details.insert("description".to_owned(), json!(text));
        }
        let deprecated = operation
            .get("deprecated")
            .is_some_and(|node| node.is(true));
        details.insert("deprecated".to_owned(), json!(deprecated));
        self.request = true;
        let mut fields = self.parameters(listed);
        let at = format!("{}/requestBody", listed.at);
        let body = operation.get("requestBody");
        if let Some(body) = body.and_then(|body| self.followed(body, &at)) {
            let content = content(&body);
            let types = content.all.iter().map(|name| {
                let form = content.json.as_ref().is_some_and(|(json, _)| json == name);
                json!({ "name": name, "form": form })
            });
            details.insert("contentTypes".to_owned(), types.collect());
            let mut field = self.body(&content);
            field.required = body.get("required").is_some_and(|node| node.is(true));
            if field.detail("description").is_none()
                && let Some(text) = body.get("description").and_then(shown)
            {
                field.put("description", text);
            }
            fields.push(field);
        }
        self.request = false;
        Entry {
            id: listed.id.clone(),
            kind: "operation",
            tags: listed.tags.clone(),
            details,
            fields,
            answers: self.answers(listed),
        }
    }

    /// The parameters in file order: the path item's, each replaced by the operation's own of the same place and name,
    /// then the operation's others.
    fn parameters(&mut self, listed: &Listed) -> Vec<Field> {
        let mut found: Vec<(String, String, Node)> = Vec::new();
        let holder = listed.at.rsplit_once('/').map_or("", |(item, _)| item);
        for (node, at) in [
            (&listed.item, holder),
            (&listed.operation, listed.at.as_str()),
        ] {
            let list = node.get("parameters").map_or(&[][..], Node::items);
            if list.len() > MAX_PARAMETERS {
                let why = format!("only the first {MAX_PARAMETERS} parameters are listed");
                self.problem(&why, at, node);
            }
            for (index, parameter) in list.iter().take(MAX_PARAMETERS).enumerate() {
                let at = format!("{at}/parameters/{index}");
                let Some(parameter) = self.followed(parameter, &at) else {
                    continue;
                };
                let text = |key| parameter.get(key).and_then(Node::text).map(str::to_owned);
                let (Some(name), Some(place)) = (text("name"), text("in")) else {
                    let why = "a parameter without 'name' or 'in' is left out";
                    self.problem(why, &at, &parameter);
                    continue;
                };
                let same = found.iter_mut().find(|(p, n, _)| *p == place && *n == name);
                match same {
                    Some(earlier) => earlier.2 = parameter,
                    None => found.push((place, name, parameter)),
                }
            }
        }
        for name in placeholders(&listed.path) {
            if !found.iter().any(|(p, n, _)| p == "path" && n == name) {
                let why = format!("the path has '{{{name}}}', which no parameter describes");
                self.problem(&why, &listed.at, &listed.operation);
                let text = undescribed();
                found.push(("path".to_owned(), name.to_owned(), text));
            }
        }
        let mut fields = Vec::new();
        for (place, name, parameter) in found {
            let place = match place.as_str() {
                "path" => Place::Path,
                "query" => Place::Query,
                "header" => Place::Header,
                "cookie" => Place::Cookie,
                _ => {
                    let why = format!("the parameter '{name}' is in '{place}', which is no place");
                    self.problem(&why, &listed.at, &parameter);
                    continue;
                }
            };
            fields.push(self.parameter(&name, place, &parameter));
        }
        fields
    }

    fn parameter(&mut self, name: &str, place: Place, parameter: &Node) -> Field {
        let content = parameter.get("content").map(|_| content(parameter));
        let media = content.and_then(|content| content.json);
        let schema = media.as_ref().map_or(parameter, |(_, media)| media);
        let mut field = self.top(schema.get("schema"), Some(name), place);
        let required = parameter.get("required").is_some_and(|node| node.is(true));
        field.required = required || place == Place::Path;
        for key in ["description", "style"] {
            if let Some(text) = parameter.get(key).and_then(Node::text) {
                field.put(key, shortened(text));
            }
        }
        for key in ["explode", "deprecated", "allowEmptyValue"] {
            if let Some(node) = parameter.get(key) {
                field.put(key, node.is(true));
            }
        }
        examples(&mut field, parameter);
        if place == Place::Cookie {
            field.mark_raw("a form cannot show a cookie");
        } else if parameter.get("content").is_some() {
            field.mark_raw("the parameter is a document of its own, as text");
        } else if field.kind == "object" {
            field.mark_raw("a form cannot show an object as a parameter");
        }
        field
    }

    /// The body of a request or an answer.
    fn body(&mut self, content: &Content) -> Field {
        let Some((_, media)) = &content.json else {
            let mut field = Field {
                kind: "any".to_owned(),
                ..Field::default()
            };
            field.mark_raw(match content.all.as_slice() {
                [] => "the specification gives no content type".to_owned(),
                all => format!("the content is not JSON: {}", all.join(", ")),
            });
            return field;
        };
        let mut field = self.top(media.get("schema"), None, Place::Body);
        examples(&mut field, media);
        field
    }

    /// The field of a whole parameter or body.
    fn top(&mut self, schema: Option<&Node>, name: Option<&str>, place: Place) -> Field {
        let at = At {
            name,
            place,
            path: "",
            depth: 0,
        };
        let Some(schema) = schema else {
            let mut field = Field {
                name: name.map(str::to_owned),
                place,
                kind: "any".to_owned(),
                ..Field::default()
            };
            field.mark_raw("the specification gives no schema");
            return field;
        };
        let schema = Layer {
            node: schema.clone(),
            chain: Vec::new(),
        };
        self.field(&schema, at)
    }

    /// The answers by status, in file order.
    fn answers(&mut self, listed: &Listed) -> Vec<Answer> {
        let mut answers = Vec::new();
        let responses = listed.operation.get("responses");
        for (status, response) in responses.map_or(&[][..], Node::entries) {
            if status.starts_with("x-") {
                continue;
            }
            let at = format!("{}/responses/{}", listed.at, escaped(status));
            let Some(response) = self.followed(response, &at) else {
                continue;
            };
            let mut details = Map::from_iter([("status".to_owned(), json!(status))]);
            if let Some(text) = response.get("description").and_then(shown) {
                details.insert("description".to_owned(), json!(text));
            }
            let content = content(&response);
            let kind = content.json.as_ref().map(|(name, _)| name);
            if let Some(name) = kind.or(content.all.first()) {
                details.insert("contentType".to_owned(), json!(name));
            }
            let body = (!content.all.is_empty()).then(|| self.body(&content));
            answers.push(Answer { details, body });
            if !self.budget.spend(status.len()) {
                break;
            }
        }
        answers
    }
}

/// The content of a body, response or parameter: `application/json`, else the first type in file order that is JSON.
fn content(holder: &Node) -> Content {
    let media = holder.get("content").map_or(&[][..], Node::entries);
    let exact = media
        .iter()
        .find(|(name, _)| base(name) == "application/json");
    let json = exact.or_else(|| media.iter().find(|(name, _)| is_json(name)));
    let first = json.map(|(name, _)| name.clone());
    let others = media.iter().map(|(name, _)| name.clone());
    let others = others.filter(|name| Some(name) != first.as_ref());
    Content {
        all: first.clone().into_iter().chain(others).collect(),
        json: json.cloned(),
    }
}

/// A media type without its parameters.
fn base(name: &str) -> String {
    let base = name.split(';').next().unwrap_or(name);
    base.trim().to_lowercase()
}

fn is_json(name: &str) -> bool {
    let base = base(name);
    base == "application/json" || base == "text/json" || base.ends_with("+json")
}

/// The example beside a schema (or the first of its named ones) counts before the schema's own.
fn examples(field: &mut Field, holder: &Node) {
    let named = holder.get("examples").map_or(&[][..], Node::entries);
    let first = named.iter().find_map(|(_, example)| example.get("value"));
    if let Some(example) = holder.get("example").or(first) {
        value(field, "example", example);
    }
}

/// The names in braces of a path.
fn placeholders(path: &str) -> impl Iterator<Item = &str> {
    let parts = path.split('{').skip(1);
    parts.filter_map(|part| part.split_once('}').map(|(name, _)| name))
}

/// A parameter that is only text.
fn undescribed() -> Node {
    let entry = |key: &str, node| Node::new(Kind::Mapping(vec![(key.to_owned(), node)]), 0, 0);
    let text = Node::new(Kind::Scalar("string".into()), 0, 0);
    entry("schema", entry("type", text))
}
