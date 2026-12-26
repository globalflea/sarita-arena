// Copyright (c) 2026 the Sarita project authors

//! The parser's place in the tokens, and how it goes on after a mistake.

use crate::error::{Issues, Place};
use crate::lexer::{Token, TokenKind};
use crate::syntax::Name;

/// A mistake that has been recorded: the caller goes on behind it.
#[derive(Debug)]
pub(super) struct Stop;

pub(super) type Parsed<T> = Result<T, Stop>;

/// The words that start a declaration.
const DECLARATIONS: [&str; 5] = ["protocol", "struct", "message", "chain", "encoding"];

pub(super) struct Parser<'a> {
    tokens: Vec<Token>,
    index: usize,
    end: Token,
    pub(super) issues: &'a mut Issues,
    /// How deep in brackets (an expression's or an array's).
    pub(super) nesting: usize,
}

impl<'a> Parser<'a> {
    pub(super) fn new(tokens: Vec<Token>, issues: &'a mut Issues) -> Parser<'a> {
        let end = tokens.last().cloned().unwrap_or(Token {
            kind: TokenKind::End,
            place: Place::default(),
            documentation: None,
        });
        Parser {
            tokens,
            index: 0,
            end,
            issues,
            nesting: 0,
        }
    }

    pub(super) fn token(&self, ahead: usize) -> &Token {
        self.tokens
            .get(self.index.saturating_add(ahead))
            .unwrap_or(&self.end)
    }

    pub(super) fn place(&self) -> Place {
        self.token(0).place
    }

    pub(super) fn bump(&mut self) {
        self.index = self.index.saturating_add(1).min(self.tokens.len());
    }

    pub(super) fn at_end(&self) -> bool {
        self.token(0).kind == TokenKind::End
    }

    /// Whether the token `ahead` is this symbol.
    pub(super) fn symbol_ahead(&self, ahead: usize, symbol: &str) -> bool {
        matches!(&self.token(ahead).kind, TokenKind::Symbol(s) if *s == symbol)
    }

    pub(super) fn at(&self, symbol: &str) -> bool {
        self.symbol_ahead(0, symbol)
    }

    pub(super) fn eat(&mut self, symbol: &str) -> bool {
        let found = self.at(symbol);
        if found {
            self.bump();
        }
        found
    }

    pub(super) fn need(&mut self, symbol: &str) -> Parsed<()> {
        if self.eat(symbol) {
            Ok(())
        } else {
            Err(self.unexpected(format!("`{symbol}`")))
        }
    }

    /// Whether the next token is `word` written bare.
    pub(super) fn at_word(&self, word: &str) -> bool {
        matches!(&self.token(0).kind, TokenKind::Name { text, quoted: false } if text == word)
    }

    pub(super) fn eat_word(&mut self, word: &str) -> bool {
        let found = self.at_word(word);
        if found {
            self.bump();
        }
        found
    }

    /// A name, bare or in backticks; `what` names it in the error.
    pub(super) fn name(&mut self, what: &str) -> Parsed<Name> {
        let token = self.token(0);
        let TokenKind::Name { text, quoted } = &token.kind else {
            return Err(self.unexpected(what));
        };
        let name = Name {
            text: text.clone(),
            quoted: *quoted,
            place: token.place,
        };
        self.bump();
        Ok(name)
    }

    /// A name where the bare `_` is none.
    pub(super) fn proper_name(&mut self, what: &str) -> Parsed<Name> {
        if self.at_word("_") {
            return Err(self.unexpected(what));
        }
        self.name(what)
    }

    pub(super) fn text(&mut self, what: &str) -> Parsed<String> {
        let TokenKind::Text(text) = &self.token(0).kind else {
            return Err(self.unexpected(what));
        };
        let text = text.clone();
        self.bump();
        Ok(text)
    }

    /// The documentation comment before the next token.
    pub(super) fn documentation(&self) -> Option<String> {
        self.token(0).documentation.clone()
    }

    /// Records that the next token does not belong here (nothing when the lexer has reported it).
    pub(super) fn unexpected(&mut self, expected: impl std::fmt::Display) -> Stop {
        let token = self.token(0);
        if token.kind != TokenKind::Bad {
            let (place, found) = (token.place, token.kind.describe());
            self.issues
                .add_expecting(place, format!("unexpected {found}"), expected);
        }
        Stop
    }

    /// Whether a declaration starts here: its word, a name (or a string) and `{`, or an import. No field looks like
    /// this: a field name is followed by `:`.
    pub(super) fn at_declaration(&self) -> bool {
        let next = &self.token(1).kind;
        let string = matches!(next, TokenKind::Text(_));
        (self.at_word("import") && string)
            || (DECLARATIONS.iter().any(|word| self.at_word(word))
                && (string || matches!(next, TokenKind::Name { .. }))
                && self.symbol_ahead(2, "{"))
    }

    /// `item`s up to `close`, with `,` between them (also after the last). After an item that ends in a block of its
    /// own the comma may be left out: `item` says so by returning `false`. Returns whether all of it was read.
    pub(super) fn list(
        &mut self,
        close: &str,
        mut item: impl FnMut(&mut Self) -> Parsed<bool>,
    ) -> bool {
        let mut whole = true;
        loop {
            if self.eat(close) {
                return whole;
            }
            if self.at_end() || self.at_declaration() {
                self.unexpected(format!("`{close}`"));
                return false;
            }
            let comma_needed = match item(self) {
                Ok(comma_needed) => comma_needed,
                Err(Stop) => {
                    whole = false;
                    self.skip_to(&[",", close]);
                    true
                }
            };
            if self.eat(",") || self.at(close) || !comma_needed {
                continue;
            }
            // Behind a mistake only the end of an outer block can stand here.
            if !whole && (self.at("}") || self.at_end() || self.at_declaration()) {
                return false;
            }
            self.unexpected(format!("`,` or `{close}`"));
            whole = false;
            self.skip_to(&[",", close]);
            if !self.eat(",") && !self.at(close) {
                return false;
            }
        }
    }

    /// Skips to one of `symbols` outside any brackets opened on the way, or to the `}` that ends the block, a
    /// declaration or the end.
    pub(super) fn skip_to(&mut self, symbols: &[&str]) {
        let mut depth = 0usize;
        while !self.at_end() {
            let here = depth == 0 && symbols.iter().any(|s| self.at(s));
            if here || (depth == 0 && self.at("}")) || self.at_declaration() {
                return;
            }
            if self.at("{") || self.at("(") || self.at("[") {
                depth = depth.saturating_add(1);
            } else if self.at("}") || self.at(")") || self.at("]") {
                depth = depth.saturating_sub(1);
            }
            self.bump();
        }
    }
}
