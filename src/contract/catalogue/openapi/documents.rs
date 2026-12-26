// Copyright (c) 2026 the Sarita project authors

//! The document and the files it refers to: what a `$ref` leads to.

use std::collections::BTreeMap;

use super::super::{FileReader, MAX_CATALOGUE_BYTES, MAX_CATALOGUE_FILES, too_many_bytes};
use crate::contract::ordered::{Node, parse_nodes};

/// References followed in one chain, and parts of `allOf` within each other.
pub(super) const MAX_CHAIN: usize = 32;

/// What references lead to. Every reference resolves against the root document and its folder, as in a contract
/// (`super::super::super::refs`).
pub(super) struct Documents<'f, 'r> {
    root: Node,
    files: &'f mut FileReader<'r>,
    /// The files read, or why one is not.
    read: BTreeMap<String, Result<Node, String>>,
    /// The references followed.
    found: BTreeMap<String, Result<Node, String>>,
    /// Bytes read so far.
    bytes: usize,
}

impl<'f, 'r> Documents<'f, 'r> {
    pub(super) fn new(root: Node, files: &'f mut FileReader<'r>, bytes: usize) -> Self {
        Documents {
            root,
            files,
            read: BTreeMap::new(),
            found: BTreeMap::new(),
            bytes,
        }
    }

    /// What `reference` leads to, or why it is not followed.
    pub(super) fn follow(&mut self, reference: &str) -> Result<Node, String> {
        if let Some(found) = self.found.get(reference) {
            return found.clone();
        }
        let found = self.find(reference);
        self.found.insert(reference.to_owned(), found.clone());
        found
    }

    fn find(&mut self, reference: &str) -> Result<Node, String> {
        let (file, pointer) = reference.split_once('#').unwrap_or((reference, ""));
        if file.contains("://") || file.starts_with("//") {
            return Err(format!("a remote reference is not followed: {reference}"));
        }
        let mut node = if file.is_empty() {
            self.root.clone()
        } else {
            self.file(file)?
        };
        let nothing = || format!("a reference to nothing: {reference}");
        if !pointer.is_empty() && !pointer.starts_with('/') {
            return Err(nothing());
        }
        for part in pointer.split('/').skip(1) {
            let key = part.replace("~1", "/").replace("~0", "~");
            let next = if node.is_sequence() {
                key.parse::<usize>().ok().and_then(|i| node.items().get(i))
            } else {
                node.get(&key)
            };
            node = next.cloned().ok_or_else(nothing)?;
        }
        Ok(node)
    }

    /// A file, read once.
    fn file(&mut self, file: &str) -> Result<Node, String> {
        if let Some(read) = self.read.get(file) {
            return read.clone();
        }
        let node = if self.read.len() >= MAX_CATALOGUE_FILES {
            Err(format!("more than {MAX_CATALOGUE_FILES} files"))
        } else {
            (self.files)(file).and_then(|text| {
                self.bytes = self.bytes.saturating_add(text.len());
                if self.bytes > MAX_CATALOGUE_BYTES {
                    return Err(too_many_bytes());
                }
                let node = parse_nodes(&text).map_err(|error| error.to_string())?;
                node.ok_or_else(|| "it holds no document".to_owned())
            })
        };
        let node = node.map_err(|why| format!("the file '{file}' cannot be read: {why}"));
        self.read.insert(file.to_owned(), node.clone());
        node
    }
}
