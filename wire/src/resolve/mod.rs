// Copyright (c) 2026 the Sarita project authors

//! The syntax tree to the model: names looked up, annotations understood, values checked against their types. What
//! depends on sizes comes after, in `check`.

mod annotations;
mod choices;
mod constants;
mod encodings;
mod fields;
mod presence;
mod protocol;
mod regions;
mod types;

use std::collections::{HashMap, HashSet};

use crate::error::{Issues, Place};
use crate::files::Sources;
use crate::limits;
use crate::model::{Encoding, Protocol};
use crate::syntax::{Body, Declaration, File, Name};

/// The model so far, and what the checks after it need to know.
pub(crate) struct Resolved {
    /// Only meaningful as a result when no issue was recorded; otherwise parts of it are placeholders.
    pub(crate) protocol: Protocol,
    /// The types (by index) with a mistake in them: nothing is said about their size.
    pub(crate) unsound: HashSet<usize>,
    /// The types the protocol block names.
    pub(crate) frames: Vec<Frame>,
    /// `pair by`: the field's name and where it is written.
    pub(crate) pairing: Option<(String, Place)>,
    /// Whether the protocol block was read completely.
    pub(crate) block_whole: bool,
}

/// A type the protocol block names.
#[derive(Debug, Clone)]
pub(crate) struct Frame {
    pub(crate) name: String,
    pub(crate) index: usize,
    /// Where the block names it.
    pub(crate) place: Place,
}

/// Everything the resolver looks names up in.
pub(super) struct Resolver<'a> {
    types: HashMap<&'a str, usize>,
    encoding_names: HashMap<&'a str, usize>,
    encodings: Vec<Encoding>,
    issues: &'a mut Issues,
}

/// The words that mean something where a type is written, so a bare declaration cannot take them.
fn means_a_type(name: &Name) -> bool {
    !name.quoted
        && (["bool", "f32", "f64", "bytes", "text", "match"].contains(&name.text.as_str())
            || types::integer_width(&name.text).is_some())
}

impl Resolver<'_> {
    fn not_too_many(&mut self, declaration: &Declaration) {
        let count = match &declaration.body {
            Body::Struct { members, .. } => members.len(),
            Body::Chain(parts) => parts.iter().map(|p| p.fields.len()).sum(),
            Body::Encoding(_) => 0,
        };
        if count > limits::MEMBERS {
            self.issues.add(
                declaration.name.place,
                format!("more than {} members", limits::MEMBERS),
            );
        }
    }
}

pub(crate) fn resolve(files: &[File], sources: &Sources, issues: &mut Issues) -> Resolved {
    let mut declared: HashMap<&str, Place> = HashMap::new();
    let mut types: Vec<&Declaration> = Vec::new();
    let mut encodings: Vec<&Declaration> = Vec::new();
    let mut resolver = Resolver {
        types: HashMap::new(),
        encoding_names: HashMap::new(),
        encodings: Vec::new(),
        issues,
    };
    for declaration in files.iter().flat_map(|f| &f.declarations) {
        let name = &declaration.name;
        let encoding = matches!(declaration.body, Body::Encoding(_));
        if means_a_type(name) {
            resolver.issues.add_expecting(
                name.place,
                format!(
                    "`{}` is a word of the language where a type is written",
                    name.text
                ),
                "another name, or this one in backticks (here and wherever it is used)",
            );
        }
        if encoding && ["ascii", "utf8"].contains(&name.text.as_str()) {
            resolver.issues.add(
                name.place,
                format!("`{}` is a built-in encoding", name.text),
            );
        }
        if let Some(first) = declared.get(name.text.as_str()) {
            resolver.issues.add(
                name.place,
                format!(
                    "`{}` is declared twice (first at {}:{}:{})",
                    name.text,
                    sources.name(first.file),
                    first.line,
                    first.column
                ),
            );
        } else {
            declared.insert(&name.text, name.place);
            if encoding {
                resolver.encoding_names.insert(&name.text, encodings.len());
            } else {
                resolver.types.insert(&name.text, types.len());
            }
        }
        if encoding {
            encodings.push(declaration);
        } else {
            types.push(declaration);
        }
    }
    if let Some(extra) = types.get(limits::TYPES) {
        resolver.issues.add(
            extra.name.place,
            format!("more than {} types", limits::TYPES),
        );
        types.truncate(limits::TYPES);
        resolver.types.retain(|_, index| *index < limits::TYPES);
    }
    resolver.encodings = encodings.iter().map(|d| resolver.encoding(d)).collect();
    let mut unsound = HashSet::new();
    let mut resolved = Vec::new();
    for (index, declaration) in types.iter().enumerate() {
        let before = resolver.issues.count();
        resolved.push(resolver.type_declaration(declaration));
        resolver.not_too_many(declaration);
        if declaration.broken || resolver.issues.count() != before {
            unsound.insert(index);
        }
    }
    let mut result = resolver.protocol(files);
    result.protocol.files = sources.names().to_vec();
    result.protocol.types = resolved;
    result.protocol.encodings = resolver.encodings;
    result.unsound = unsound;
    result
}
