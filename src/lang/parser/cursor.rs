// Copyright (c) 2026 the Sarita project authors

//! The parser's position in the token list, and the small helpers every grammar rule uses.

use std::collections::BTreeMap;

use super::MAX_BLOCK_DEPTH;
use crate::lang::Duration;
use crate::lang::error::{Position, SourceLocation, SyntaxError, SyntaxErrorKind};
use crate::lang::lexer::{DocComment, Lexed};
use crate::lang::source_map::SourceMap;
use crate::lang::token::{Keyword, Token, TokenKind};

/// A recursive-descent parser over one file's tokens.
pub(crate) struct Parser<'a> {
    tokens: Vec<Token>,
    pub(super) index: usize,
    file: &'a str,
    /// Locations recorded while parsing a scenario.
    pub(super) source_map: SourceMap,
    /// The role whose rules are being parsed (their source paths are role-qualified).
    pub(super) current_role: Option<String>,
    /// Current nesting of expression parts (see `MAX_EXPRESSION_NESTING`).
    pub(super) expression_nesting: usize,
    block_depth: usize,
    /// Documentation comments no declaration has taken yet, by the index of the token after them.
    pub(super) documentation: BTreeMap<usize, DocComment>,
    /// The first documentation comment followed by another one before the same token (the nearer one counts).
    pub(super) superseded: Option<Position>,
    /// The first ordinary comment.
    pub(super) ordinary: Option<Position>,
}

const EOF: TokenKind = TokenKind::Eof;

impl<'a> Parser<'a> {
    pub(crate) fn new(lexed: Lexed, file: &'a str) -> Parser<'a> {
        let mut documentation = BTreeMap::new();
        let mut superseded = None;
        for comment in lexed.documentation {
            if let Some(earlier) = documentation.insert(comment.before_token, comment) {
                superseded.get_or_insert(earlier.position);
            }
        }
        Parser {
            tokens: lexed.tokens,
            index: 0,
            file,
            source_map: SourceMap::default(),
            current_role: None,
            expression_nesting: 0,
            block_depth: 0,
            documentation,
            superseded,
            ordinary: lexed.ordinary,
        }
    }

    pub(super) fn peek(&self) -> &TokenKind {
        self.tokens
            .get(self.index)
            .map_or(&EOF, |token| &token.kind)
    }

    pub(super) fn peek_next(&self) -> &TokenKind {
        self.tokens
            .get(self.index + 1)
            .map_or(&EOF, |token| &token.kind)
    }

    pub(super) fn at_end(&self) -> bool {
        *self.peek() == TokenKind::Eof
    }

    /// Where the next token is (at the end: where the file ends).
    pub(super) fn position(&self) -> Position {
        self.tokens
            .get(self.index)
            .or(self.tokens.last())
            .map_or(Position::START, |token| token.position)
    }

    /// Where the token just consumed is.
    pub(super) fn previous_position(&self) -> Position {
        match self.index.checked_sub(1).and_then(|i| self.tokens.get(i)) {
            Some(token) => token.position,
            None => self.position(),
        }
    }

    pub(super) fn location(&self, position: Position) -> SourceLocation {
        SourceLocation::new(self.file, position)
    }

    /// Consumes the next token and returns it (the end of file is never consumed).
    pub(super) fn advance(&mut self) -> TokenKind {
        let kind = self.peek().clone();
        if !self.at_end() {
            self.index += 1;
        }
        kind
    }

    /// Steps back one token (only after an `advance`).
    pub(super) fn retreat(&mut self) {
        self.index = self.index.saturating_sub(1);
    }

    /// Consumes the next token if it is `kind`.
    pub(super) fn eat(&mut self, kind: &TokenKind) -> bool {
        let found = self.peek() == kind;
        if found {
            self.advance();
        }
        found
    }

    /// Consumes the keyword `keyword` if it is next.
    pub(super) fn eat_keyword(&mut self, keyword: Keyword) -> bool {
        self.eat(&TokenKind::Keyword(keyword))
    }

    pub(super) fn at_keyword(&self, keyword: Keyword) -> bool {
        *self.peek() == TokenKind::Keyword(keyword)
    }

    /// An error at the next token: `expected` is what the grammar allows there.
    pub(super) fn unexpected(&self, expected: impl Into<String>) -> SyntaxError {
        self.error_at(
            self.position(),
            SyntaxErrorKind::UnexpectedToken {
                found: self.peek().to_string(),
                expected: expected.into(),
            },
        )
    }

    pub(super) fn error_at(&self, position: Position, kind: SyntaxErrorKind) -> SyntaxError {
        SyntaxError {
            location: self.location(position),
            kind,
        }
    }

    pub(super) fn invalid_property(
        &self,
        position: Position,
        name: impl Into<String>,
        context: impl Into<String>,
    ) -> SyntaxError {
        self.error_at(
            position,
            SyntaxErrorKind::InvalidProperty {
                name: name.into(),
                context: context.into(),
            },
        )
    }

    /// Consumes `kind` or fails with `expected`.
    pub(super) fn expect(&mut self, kind: &TokenKind, expected: &str) -> Result<(), SyntaxError> {
        if self.eat(kind) {
            Ok(())
        } else {
            Err(self.unexpected(expected))
        }
    }

    pub(super) fn expect_keyword(
        &mut self,
        keyword: Keyword,
        expected: &str,
    ) -> Result<(), SyntaxError> {
        self.expect(&TokenKind::Keyword(keyword), expected)
    }

    pub(super) fn expect_end(&self, expected: &str) -> Result<(), SyntaxError> {
        if self.at_end() {
            Ok(())
        } else {
            Err(self.unexpected(expected))
        }
    }

    pub(super) fn expect_identifier(&mut self, what: &str) -> Result<String, SyntaxError> {
        match self.peek() {
            TokenKind::Identifier(name) => {
                let name = name.clone();
                self.advance();
                Ok(name)
            }
            _ => Err(self.unexpected(what)),
        }
    }

    pub(super) fn expect_string(&mut self, what: &str) -> Result<String, SyntaxError> {
        match self.peek() {
            TokenKind::Str(text) => {
                let text = text.clone();
                self.advance();
                Ok(text)
            }
            _ => Err(self.unexpected(what)),
        }
    }

    pub(super) fn expect_duration(&mut self, what: &str) -> Result<Duration, SyntaxError> {
        match *self.peek() {
            TokenKind::Duration(duration) => {
                self.advance();
                Ok(duration)
            }
            _ => Err(self.unexpected(what)),
        }
    }

    /// Whether the next token is the identifier `word` (a contextual word such as `expect` or `where`).
    pub(super) fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), TokenKind::Identifier(w) if w == word)
    }

    /// Consumes the identifier `word` if it is next.
    pub(super) fn take_word(&mut self, word: &str) -> bool {
        let found = self.is_word(word);
        if found {
            self.advance();
        }
        found
    }

    /// Runs `body` one block level deeper, failing past `MAX_BLOCK_DEPTH`.
    pub(super) fn in_block<T>(
        &mut self,
        body: impl FnOnce(&mut Self) -> Result<T, SyntaxError>,
    ) -> Result<T, SyntaxError> {
        if self.block_depth >= MAX_BLOCK_DEPTH {
            return Err(self.error_at(
                self.position(),
                SyntaxErrorKind::TooDeep {
                    what: "block",
                    limit: MAX_BLOCK_DEPTH,
                },
            ));
        }
        self.block_depth += 1;
        let result = body(self);
        self.block_depth -= 1;
        result
    }
}
