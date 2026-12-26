// Copyright (c) 2026 the Sarita project authors

//! A described protocol's messages as catalogue entries: for each direction the messages that its type can be, then
//! that type itself when it is no message; last the messages that nothing sends on its own.

mod choices;
mod fields;
mod values;

use std::collections::BTreeSet;

use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::messages_in;
use sarita_arena_wire::model::{Body, Exchange};
use serde_json::{Map, json};

use super::budget::Budget;
use super::{Answer, Catalogue, Entry, MAX_ENTRIES, matches, shortened};
use fields::Walker;

/// An entry that has not been read yet.
struct Listed<'a> {
    id: String,
    /// The message (or the type itself) that a scenario names.
    name: &'a str,
    /// The type that is encoded.
    ty: &'a str,
    /// `request`, `answer`, `message`, or `part` for a message that is only a part of others.
    direction: &'static str,
}

pub(super) fn read(protocol: &Protocol, filter: Option<&str>) -> Catalogue {
    let all = listed(protocol);
    let documentation = |name: &str| {
        let declared = protocol.type_named(name)?;
        declared.documentation.as_deref()
    };
    let wanted = |entry: &&Listed<'_>| {
        let texts = [entry.id.as_str(), entry.name];
        matches(filter, texts.into_iter().chain(documentation(entry.name)))
    };
    let wanted: Vec<&Listed<'_>> = all.iter().filter(wanted).collect();
    let mut catalogue = Catalogue {
        kind: "protocol",
        name: protocol.name.clone(),
        title: protocol.name.clone(),
        total: wanted.len(),
        ..Catalogue::default()
    };
    let mut budget = Budget::new();
    for entry in wanted.into_iter().take(MAX_ENTRIES) {
        if !budget.next_entry() {
            break;
        }
        let mut details = Map::from_iter([
            ("name".to_owned(), json!(entry.name)),
            ("messageType".to_owned(), json!(entry.ty)),
            ("direction".to_owned(), json!(entry.direction)),
        ]);
        if let Some(text) = documentation(entry.name) {
            let first = text.lines().next().unwrap_or(text);
            details.insert("summary".to_owned(), json!(shortened(first)));
            details.insert("description".to_owned(), json!(shortened(text)));
        }
        let answers = all
            .iter()
            .filter(|other| entry.direction == "request" && answers(protocol, other));
        catalogue.entries.push(Entry {
            id: entry.id.clone(),
            kind: "message",
            tags: Vec::new(),
            details,
            fields: vec![Walker::new(protocol, entry.name, &mut budget).body(entry.ty)],
            answers: answers
                .map(|answer| Answer {
                    details: Map::from_iter([
                        ("message".to_owned(), json!(answer.name)),
                        ("entry".to_owned(), json!(answer.id)),
                    ]),
                    body: None,
                })
                .collect(),
        });
    }
    catalogue
}

/// Whether `entry` can be an answer.
fn answers(protocol: &Protocol, entry: &Listed<'_>) -> bool {
    matches!(&protocol.exchange, Exchange::RequestResponse { response, .. } if response == entry.ty)
        && entry.direction != "part"
}

fn listed(protocol: &Protocol) -> Vec<Listed<'_>> {
    let directions = match &protocol.exchange {
        Exchange::RequestResponse {
            request, response, ..
        } if request == response => vec![(request, "request")],
        Exchange::RequestResponse {
            request, response, ..
        } => vec![(request, "request"), (response, "answer")],
        Exchange::Message { message, .. } => vec![(message, "message")],
    };
    let mut listed = Vec::new();
    let mut seen = BTreeSet::new();
    for (ty, direction) in directions {
        let mut names = messages_in(protocol, ty);
        if !names.contains(&ty.as_str()) {
            names.push(ty);
        }
        for name in names {
            seen.insert(name);
            let id = if name == ty {
                name.to_owned()
            } else {
                format!("{ty}/{name}")
            };
            listed.push(Listed {
                id,
                name,
                ty,
                direction,
            });
        }
    }
    for declared in &protocol.types {
        let name = declared.name.as_str();
        if matches!(declared.body, Body::Struct { message: true, .. }) && !seen.contains(name) {
            listed.push(Listed {
                id: name.to_owned(),
                name,
                ty: name,
                direction: "part",
            });
        }
    }
    listed
}
