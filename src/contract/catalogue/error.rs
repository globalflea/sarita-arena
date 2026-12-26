// Copyright (c) 2026 the Sarita project authors

//! Why there is no catalogue, and what is wrong in a source that has one.

use serde_json::{Map, Value as Json, json};
use thiserror::Error;

/// Why a file has no catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CatalogueError {
    /// The file cannot be read or parsed.
    #[error("cannot read {file}: {why}")]
    Unreadable {
        /// The file.
        file: String,
        /// Why.
        why: String,
        /// Line and column, from 1, when the parser gives them.
        place: Option<(usize, usize)>,
    },
    /// Larger than the bound.
    #[error("{file} is {why}")]
    TooLarge {
        /// The file.
        file: String,
        /// The bound, in words.
        why: String,
    },
    /// Another format or version.
    #[error("{file} is {found}; the catalogue reads OpenAPI 3.0 and 3.1")]
    NotOpenApi {
        /// The file.
        file: String,
        /// What it is instead.
        found: String,
    },
}

/// A mistake in a source, or something in it that the catalogue leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Problem {
    /// What is wrong.
    pub message: String,
    /// Where: a JSON pointer into the document.
    pub at: String,
    /// Line and column, from 1, when the parser gives them (YAML).
    pub place: Option<(usize, usize)>,
}

impl Problem {
    /// The JSON form.
    pub fn to_json(&self) -> Json {
        let mut out = Map::new();
        out.insert("message".to_owned(), json!(self.message));
        out.insert("at".to_owned(), json!(self.at));
        if let Some((line, column)) = self.place {
            out.insert("line".to_owned(), json!(line));
            out.insert("column".to_owned(), json!(column));
        }
        Json::Object(out)
    }
}
