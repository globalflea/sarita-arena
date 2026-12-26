// Copyright (c) 2026 the Sarita project authors

//! Annotations as written: `@name` or `@name(argument, label: argument, …)`. What they mean is checked later, so an
//! unknown one is one error, whatever its arguments.

use super::cursor::{Parsed, Parser, Stop};
use crate::lexer::TokenKind;
use crate::syntax::{Annotation, Argument, Value};

impl Parser<'_> {
    pub(super) fn annotation(&mut self) -> Parsed<Annotation> {
        self.need("@")?;
        let name = self.proper_name("an annotation's name")?;
        let mut arguments = Vec::new();
        if self.eat("(") {
            let whole = self.list(")", |p| {
                arguments.push(p.argument()?);
                Ok(true)
            });
            if !whole {
                return Err(Stop);
            }
        }
        Ok(Annotation { name, arguments })
    }

    fn argument(&mut self) -> Parsed<Argument> {
        let named = matches!(self.token(0).kind, TokenKind::Name { .. });
        let label = if named && self.symbol_ahead(1, ":") {
            let label = self.name("a label")?;
            self.bump();
            Some(label)
        } else {
            None
        };
        let place = self.place();
        let value = match self.token(0).kind {
            TokenKind::Text(_) => Value::Text(self.text("a string")?),
            TokenKind::Name { .. } => {
                let first = self.proper_name("a field's name")?;
                if self.eat("..") {
                    Value::Range(first, self.proper_name("the last field's name")?)
                } else {
                    Value::Word(first)
                }
            }
            _ => Value::Number(self.number()?.value),
        };
        Ok(Argument {
            label,
            place,
            value,
        })
    }
}
