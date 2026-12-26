// Copyright (c) 2026 the Sarita project authors

//! Values against their types: constants and named values.

use std::collections::HashSet;

use super::Resolver;
use super::types::{fits, integer, shown};
use crate::error::Place;
use crate::model::{Constant, EnumerationValue, Field, TextEncoding, Type};
use crate::syntax::{self, Enumeration, Literal};

impl Resolver<'_> {
    pub(super) fn enumeration(
        &mut self,
        written: &Enumeration,
        ty: &Type,
    ) -> Vec<EnumerationValue> {
        let Some(width) = integer(ty) else {
            self.issues.add_expecting(
                written.place,
                "named values on a field that is not an integer",
                "`uN` or `iN` before `enum`",
            );
            return Vec::new();
        };
        if written.values.is_empty() {
            self.issues.add(written.place, "an `enum` without values");
        }
        let (mut names, mut numbers) = (HashSet::new(), HashSet::new());
        let mut values = Vec::new();
        for (name, number, documentation) in &written.values {
            if !names.insert(name.text.as_str()) {
                self.issues.add(
                    name.place,
                    format!("the value `{}` is named twice", name.text),
                );
            }
            let value = number
                .value
                .as_whole()
                .filter(|v| fits(*v, width.0, width.1));
            let Some(value) = value else {
                self.issues.add(
                    number.place,
                    format!("{} does not fit `{}`", number.value, shown(width)),
                );
                continue;
            };
            if !numbers.insert(value) {
                self.issues.add(
                    number.place,
                    format!("the value {value} already has a name"),
                );
            }
            values.push(EnumerationValue {
                name: name.text.clone(),
                value,
                documentation: documentation.clone(),
            });
        }
        values
    }

    /// `= value`: fits the field's type.
    pub(super) fn constant(&mut self, written: &syntax::Field, field: &mut Field) {
        let Some(constant) = &written.constant else {
            return;
        };
        let place = constant.place;
        field.constant = match (&constant.value, &field.ty) {
            (Literal::Flag(value), Type::Bool) => Some(Constant::Flag(*value)),
            (Literal::Number(value), Type::Float(_)) => Some(Constant::Number(*value)),
            (Literal::Number(value), ty) if integer(ty).is_some() => {
                let width = integer(ty).unwrap_or((0, false));
                let fitting = value.as_whole().filter(|v| fits(*v, width.0, width.1));
                if fitting.is_none() {
                    self.issues.add(
                        place,
                        format!("the constant {value} does not fit `{}`", shown(width)),
                    );
                }
                fitting.map(Constant::Integer)
            }
            (Literal::Text(text), Type::Text { length, encoding }) => {
                self.text_constant(place, text, *length, encoding);
                Some(Constant::Text(text.clone()))
            }
            (Literal::Text(text), Type::Bytes(Some(length))) => {
                let bytes = hexadecimal(text)
                    .filter(|b| u64::try_from(b.len()).is_ok_and(|count| count == *length));
                if bytes.is_none() {
                    self.issues.add_expecting(
                        place,
                        format!("the constant is not {length} bytes"),
                        "two hexadecimal digits for each byte, such as \"0aff\"",
                    );
                }
                bytes.map(Constant::Bytes)
            }
            (_, ty) => {
                let expected = match ty {
                    Type::Bool => "`true` or `false`",
                    Type::Float(_) | Type::Unsigned(_) | Type::Signed(_) => "a number",
                    Type::Text { .. } => "a string",
                    Type::Bytes(Some(_)) => "a string of hexadecimal digits",
                    _ => "no constant (only numbers, `bool`, `text(n)` and `bytes(n)` have one)",
                };
                self.issues.add_expecting(
                    place,
                    "the constant does not fit the field's type",
                    expected,
                );
                None
            }
        };
    }

    fn text_constant(&mut self, place: Place, text: &str, length: u64, encoding: &TextEncoding) {
        let count = match encoding {
            TextEncoding::Utf8 => text.len(),
            _ => text.chars().count(),
        };
        if u64::try_from(count).is_ok_and(|count| count != length) {
            self.issues.add(
                place,
                format!("the constant is {count} long, the field {length}"),
            );
        }
        let encoded = |c: char| match encoding {
            TextEncoding::Ascii => c.is_ascii(),
            TextEncoding::Utf8 => true,
            TextEncoding::Declared { index, .. } => {
                self.encodings.get(*index).is_none_or(|encoding| {
                    encoding.codes.iter().any(|range| {
                        u32::from(c)
                            .checked_sub(u32::from(range.first))
                            .is_some_and(|n| n <= range.to.saturating_sub(range.from))
                    })
                })
            }
        };
        if let Some(c) = text.chars().find(|c| !encoded(*c)) {
            self.issues.add(
                place,
                format!(
                    "the character '{}' is not in the field's encoding",
                    c.escape_debug()
                ),
            );
        }
    }
}

fn hexadecimal(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> = text
        .chars()
        .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
        .collect();
    let digits = digits.filter(|d| d.len().is_multiple_of(2))?;
    Some(
        digits
            .chunks(2)
            .map(|pair| pair.iter().fold(0u8, |byte, d| (byte << 4) | d))
            .collect(),
    )
}
