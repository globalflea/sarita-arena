// Copyright (c) 2026 the Sarita project authors

//! Constant expressions, evaluated exactly while they are parsed: `+ - * / ^`, brackets, a sign. `^` binds tightest
//! and to the right; a sign binds looser than `^` (`-2^2` is -4).

use super::cursor::{Parsed, Parser, Stop};
use crate::error::Place;
use crate::lexer::TokenKind;
use crate::limits;
use crate::ratio::Ratio;
use crate::syntax::Number;

impl Parser<'_> {
    pub(super) fn number(&mut self) -> Parsed<Number> {
        let place = self.place();
        let value = self.sum()?;
        Ok(Number { value, place })
    }

    /// `a` or `a..=b`.
    pub(super) fn range(&mut self) -> Parsed<(Number, Number)> {
        let from = self.number()?;
        if self.at("..") {
            return Err(self.unexpected("`..=` (a range of values includes its end)"));
        }
        let to = if self.eat("..=") {
            self.number()?
        } else {
            from
        };
        Ok((from, to))
    }

    fn sum(&mut self) -> Parsed<Ratio> {
        let mut left = self.product()?;
        loop {
            let place = self.place();
            if self.eat("+") {
                let right = self.product()?;
                left = self.held(place, left.plus(right))?;
            } else if self.eat("-") {
                let right = self.product()?;
                left = self.held(place, left.minus(right))?;
            } else {
                return Ok(left);
            }
        }
    }

    fn product(&mut self) -> Parsed<Ratio> {
        let mut left = self.signed()?;
        loop {
            let place = self.place();
            if self.eat("*") {
                let right = self.signed()?;
                left = self.held(place, left.times(right))?;
            } else if self.eat("/") {
                let right = self.signed()?;
                if right == Ratio::whole(0) {
                    self.issues.add(place, "division by zero");
                    return Err(Stop);
                }
                left = self.held(place, right.inverse().and_then(|r| left.times(r)))?;
            } else {
                return Ok(left);
            }
        }
    }

    fn signed(&mut self) -> Parsed<Ratio> {
        let place = self.place();
        if self.eat("-") {
            let value = self.nested(place, Self::signed)?;
            return self.held(place, value.negated());
        }
        let base = self.operand()?;
        let place = self.place();
        if self.eat("^") {
            let exponent = self.nested(place, Self::signed)?;
            return self.held(place, base.power(exponent));
        }
        Ok(base)
    }

    fn operand(&mut self) -> Parsed<Ratio> {
        let place = self.place();
        if let TokenKind::Integer(value) = self.token(0).kind {
            self.bump();
            return Ok(Ratio::whole(value));
        }
        if self.eat("(") {
            let value = self.nested(place, Self::sum)?;
            self.need(")")?;
            return Ok(value);
        }
        Err(self.unexpected("a number"))
    }

    /// `parse`, one level deeper.
    pub(super) fn nested<T>(
        &mut self,
        place: Place,
        parse: impl FnOnce(&mut Self) -> Parsed<T>,
    ) -> Parsed<T> {
        if self.nesting >= limits::NESTING {
            self.issues.add(
                place,
                format!("nested deeper than {} levels", limits::NESTING),
            );
            return Err(Stop);
        }
        self.nesting = self.nesting.saturating_add(1);
        let result = parse(self);
        self.nesting = self.nesting.saturating_sub(1);
        result
    }

    fn held(&mut self, place: Place, value: Option<Ratio>) -> Parsed<Ratio> {
        value.ok_or_else(|| {
            self.issues
                .add(place, "the result of this operation is too large to hold exactly, or not a number (powers are whole numbers from -127 to 127)");
            Stop
        })
    }
}
