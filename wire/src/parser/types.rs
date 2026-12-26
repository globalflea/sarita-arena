// Copyright (c) 2026 the Sarita project authors

//! Types: names, `bytes`, `text`, arrays, and `match` as the type of a field.

use super::cursor::{Parsed, Parser, Stop};
use crate::syntax::{Arm, Match, Pattern, Type, TypeKind};

impl Parser<'_> {
    /// The type of a field: any type, or a choice.
    pub(super) fn field_type(&mut self) -> Parsed<Type> {
        let place = self.place();
        if !self.eat_word("match") {
            return self.plain_type();
        }
        let selectors = if self.eat("(") {
            let mut names = Vec::new();
            let whole = self.list(")", |p| {
                names.push(p.proper_name("a field's name")?);
                Ok(true)
            });
            if !whole {
                return Err(Stop);
            }
            if names.len() < 2 {
                self.issues.add_expecting(
                    place,
                    "a tuple of fewer than two fields",
                    "`match field { … }` or `match (one, other) { … }`",
                );
                return Err(Stop);
            }
            names
        } else {
            vec![self.proper_name("the name of an earlier field, or a tuple of them")?]
        };
        self.need("{")?;
        let mut arms = Vec::new();
        let whole = self.list("}", |p| {
            arms.push(p.arm(selectors.len())?);
            Ok(true)
        });
        if !whole {
            return Err(Stop);
        }
        Ok(Type {
            place,
            kind: TypeKind::Match(Match { selectors, arms }),
        })
    }

    fn arm(&mut self, selectors: usize) -> Parsed<Arm> {
        let place = self.place();
        let mut patterns = Vec::new();
        if self.eat_word("_") {
            patterns.resize(selectors, Pattern::Any);
        } else if selectors == 1 {
            patterns.push(self.pattern()?);
        } else {
            if !self.eat("(") {
                return Err(self.unexpected(format!(
                    "a tuple of {selectors} values, or `_` for everything else"
                )));
            }
            let whole = self.list(")", |p| {
                let pattern = if p.eat_word("_") {
                    Pattern::Any
                } else {
                    p.pattern()?
                };
                patterns.push(pattern);
                Ok(true)
            });
            if !whole {
                return Err(Stop);
            }
            if patterns.len() != selectors {
                self.issues.add_expecting(
                    place,
                    format!("a tuple of {}", patterns.len()),
                    format!("{selectors} values, one for each selector"),
                );
                return Err(Stop);
            }
        }
        self.need("=>")?;
        if self.at_word("match") {
            return Err(self.unexpected("a type (a `match` inside a `match` goes into a struct)"));
        }
        let ty = self.plain_type()?;
        Ok(Arm {
            place,
            patterns,
            ty,
        })
    }

    fn pattern(&mut self) -> Parsed<Pattern> {
        let place = self.place();
        if self.eat_word("true") {
            return Ok(Pattern::Flag(true, place));
        }
        if self.eat_word("false") {
            return Ok(Pattern::Flag(false, place));
        }
        let (from, to) = self.range()?;
        Ok(Pattern::Values(from, to))
    }

    fn plain_type(&mut self) -> Parsed<Type> {
        let place = self.place();
        let kind = if self.eat("[") {
            let element = self.nested(place, Self::plain_type)?;
            let count = if self.eat(";") {
                Some(self.number()?)
            } else {
                None
            };
            if !self.eat("]") {
                return Err(self.unexpected("`]` or `; count`"));
            }
            TypeKind::Array(Box::new(element), count)
        } else if self.eat_word("bytes") {
            let mut length = None;
            if self.eat("(") {
                length = Some(self.number()?);
                self.need(")")?;
            }
            TypeKind::Bytes(length)
        } else if self.eat_word("text") {
            if !self.eat("(") {
                return Err(self.unexpected("`(length)` or `(length, Encoding)`"));
            }
            let length = self.number()?;
            let encoding = if self.eat(",") {
                Some(self.proper_name("an encoding's name")?)
            } else {
                None
            };
            self.need(")")?;
            TypeKind::Text(length, encoding)
        } else {
            TypeKind::Named(self.proper_name("a type")?)
        };
        Ok(Type { place, kind })
    }
}
