// Copyright (c) 2026 the Sarita project authors

//! Fields (`name: type enum { … } = value @annotation(…)`) and presence maps.

use super::cursor::{Parsed, Parser, Stop};
use crate::lexer::TokenKind;
use crate::syntax::{Constant, Enumeration, Field, Literal, Presence};

impl Parser<'_> {
    /// One field. Its documentation is the comment before its name.
    pub(super) fn field(&mut self) -> Parsed<Field> {
        let documentation = self.documentation();
        self.documented_field(documentation)
    }

    fn documented_field(&mut self, documentation: Option<String>) -> Parsed<Field> {
        let name = self.name("a field's name")?;
        self.need(":")?;
        let ty = self.field_type()?;
        let enumeration = if self.at_word("enum") {
            Some(self.enumeration()?)
        } else {
            None
        };
        let mut constant: Option<Constant> = None;
        let mut annotations = Vec::new();
        loop {
            let place = self.place();
            if self.at("@") {
                annotations.push(self.annotation()?);
            } else if self.eat("=") {
                let value = self.literal()?;
                if constant.is_some() {
                    self.issues.add(place, "a second constant for this field");
                    return Err(Stop);
                }
                constant = Some(Constant { place, value });
            } else {
                break;
            }
        }
        Ok(Field {
            name,
            documentation,
            ty,
            enumeration,
            constant,
            annotations,
        })
    }

    fn enumeration(&mut self) -> Parsed<Enumeration> {
        let place = self.place();
        self.bump();
        self.need("{")?;
        let mut values = Vec::new();
        let whole = self.list("}", |p| {
            let documentation = p.documentation();
            let name = p.proper_name("a value's name")?;
            p.need("=")?;
            values.push((name, p.number()?, documentation));
            Ok(true)
        });
        if whole {
            Ok(Enumeration { place, values })
        } else {
            Err(Stop)
        }
    }

    fn literal(&mut self) -> Parsed<Literal> {
        if self.eat_word("true") {
            return Ok(Literal::Flag(true));
        }
        if self.eat_word("false") {
            return Ok(Literal::Flag(false));
        }
        match self.token(0).kind {
            TokenKind::Text(_) => Ok(Literal::Text(self.text("a string")?)),
            TokenKind::Name { .. } => Err(self.unexpected("a number, `true`, `false` or a string")),
            _ => Ok(Literal::Number(self.number()?.value)),
        }
    }

    /// `presence(bits: 7, extended) { slot => name: Type, … }`.
    pub(super) fn presence(&mut self) -> Parsed<Presence> {
        let place = self.place();
        self.bump();
        self.need("(")?;
        let mut parameters = Vec::new();
        let read = self.list(")", |p| {
            let name = p.name("`bits: n`, `bytes: n` or `extended`")?;
            let value = if p.eat(":") { Some(p.number()?) } else { None };
            parameters.push((name, value));
            Ok(true)
        });
        self.need("{")?;
        let mut slots = Vec::new();
        let whole = self.list("}", |p| {
            let documentation = p.documentation();
            let slot = p.number()?;
            p.need("=>")?;
            // The comment before the slot documents its member, unless there is one before the name.
            let documentation = p.documentation().or(documentation);
            slots.push((slot, p.documented_field(documentation)?));
            Ok(true)
        });
        if read && whole {
            Ok(Presence {
                place,
                parameters,
                slots,
            })
        } else {
            Err(Stop)
        }
    }
}
