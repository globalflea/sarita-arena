// Copyright (c) 2026 the Sarita project authors

//! Documentation comments while parsing: each declaration that can have one takes the comment before its first
//! token. A comment nobody takes is ignored, like an ordinary comment; `fmt --write` asks for it by
//! [`first_lost_comment`].

use super::{Parser, parse_any};
use crate::lang::error::{Position, SyntaxError};

/// Why printing a file would lose a comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LostCommentKind {
    /// An ordinary comment (`//`, `#`, `/* … */`).
    Ordinary,
    /// A documentation comment (`///`, `/** … */`) that is not directly before a declaration that takes one.
    Unattached,
}

/// A comment that is not part of the parsed form, so printing the file would lose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LostComment {
    /// What kind of comment.
    pub kind: LostCommentKind,
    /// Where it starts.
    pub position: Position,
}

/// The first comment of `source` (any `.arena` file) that printing its parsed form would lose, if any.
/// Documentation comments attached to declarations are printed back, so they do not count.
pub fn first_lost_comment(source: &str, file: &str) -> Result<Option<LostComment>, SyntaxError> {
    parse_any(source, file).map(|(_, lost)| lost)
}

impl Parser<'_> {
    /// The documentation of the declaration starting at the next token.
    pub(super) fn documentation(&mut self) -> Option<String> {
        self.documentation.remove(&self.index).map(|doc| doc.text)
    }

    /// The documentation of the declaration whose first word was just consumed.
    pub(super) fn declared_documentation(&mut self) -> Option<String> {
        let first = self.index.checked_sub(1)?;
        self.documentation.remove(&first).map(|doc| doc.text)
    }

    /// The first comment not in the parsed form, once the whole file is parsed.
    pub(super) fn lost_comment(&self) -> Option<LostComment> {
        let unattached = self.documentation.values().map(|doc| doc.position);
        let unattached = unattached.chain(self.superseded).min();
        let lost = |kind| move |position| LostComment { kind, position };
        let ordinary = self.ordinary.map(lost(LostCommentKind::Ordinary));
        let unattached = unattached.map(lost(LostCommentKind::Unattached));
        ordinary
            .into_iter()
            .chain(unattached)
            .min_by_key(|comment| comment.position)
    }
}
