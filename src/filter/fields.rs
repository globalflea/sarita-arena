// Copyright (c) 2026 the Sarita project authors

//! Fields and payload paths: `n`, `time`, …, `payload`, `payload.a.b`, `payload["any name"]`, `payload[3]`,
//! `payload[*]`, in any mix (`payload.items[*].id`). A path is written without white space.

use super::ast::{Field, Segment};
use super::error::FilterError;
use super::lexer::Kind;
use super::parser::{FIELDS, Parser};

impl Parser<'_> {
    pub(crate) fn field(&mut self) -> Result<Field, FilterError> {
        let token = self.take()?;
        let Kind::Word(word) = &token.kind else {
            return Err(self
                .error(&token, token.kind.unexpected())
                .expecting(FIELDS));
        };
        let (head, rest) = word
            .split_once('.')
            .map_or((word.as_str(), None), |(h, r)| (h, Some(r)));
        if head != "payload" {
            let field = match head {
                "n" => Field::N,
                "time" => Field::Time,
                "source" => Field::Source,
                "type" => Field::Type,
                "class" => Field::Class,
                "text" => Field::Text,
                _ => {
                    return Err(self
                        .error(&token, format!("unknown field '{word}'"))
                        .expecting(FIELDS));
                }
            };
            if rest.is_some()
                || self
                    .source
                    .get(self.pos..)
                    .is_some_and(|r| r.starts_with('['))
            {
                return Err(self
                    .error(&token, format!("'{head}' has no path"))
                    .expecting("a path only after 'payload'"));
            }
            return Ok(field);
        }
        let mut segments = Vec::new();
        if let Some(rest) = rest {
            self.names(rest, token.start.saturating_add(8), &mut segments)?;
        }
        loop {
            let rest = self.source.get(self.pos..).unwrap_or_default();
            if rest.starts_with('[') {
                self.take()?;
                segments.push(self.bracket()?);
            } else if rest.starts_with('.') {
                let token = self.take()?;
                let Kind::Word(word) = &token.kind else { break };
                let names = word.strip_prefix('.').unwrap_or(word).to_owned();
                self.names(&names, token.start.saturating_add(1), &mut segments)?;
            } else {
                break;
            }
        }
        Ok(Field::Payload(segments))
    }

    /// `a.b.c` (after a dot) at byte `at`.
    fn names(&self, text: &str, at: usize, segments: &mut Vec<Segment>) -> Result<(), FilterError> {
        let mut offset = at;
        for name in text.split('.') {
            if name.is_empty() || name.contains(['*', '?']) {
                return Err(
                    FilterError::at(self.source, offset, "bad member name in the path").expecting(
                        "a name of letters, digits, '_' and '-', or [\"any name\"], [3] or [*]",
                    ),
                );
            }
            segments.push(Segment::Name(name.to_owned()));
            offset = offset.saturating_add(name.len()).saturating_add(1);
        }
        Ok(())
    }

    /// After `[`: `"name"]`, `3]` or `*]`.
    fn bracket(&mut self) -> Result<Segment, FilterError> {
        let token = self.take()?;
        let segment = match &token.kind {
            Kind::Str(name) => Segment::Name(name.clone()),
            Kind::Word(word) if word == "*" => Segment::Any,
            Kind::Word(word) if word.chars().all(|c| c.is_ascii_digit()) => match word.parse() {
                Ok(index) => Segment::Index(index),
                Err(_) => return Err(self.error(&token, "array index out of range")),
            },
            other => {
                return Err(self
                    .error(&token, other.unexpected())
                    .expecting("a quoted name, an index or '*'"));
            }
        };
        self.expect(Kind::CloseBracket, "']'")?;
        Ok(segment)
    }
}
