// Copyright (c) 2026 the Sarita project authors

//! What each annotation means, and which fields may carry it.

use std::collections::HashSet;

use super::Resolver;
use super::fields::{Scope, Site};
use super::types::{integer, shown};
use crate::error::Place;
use crate::model::{Digits, Endian, Field, Type};
use crate::ratio::Ratio;
use crate::syntax::{self, Annotation, Value};

const KNOWN: &str = "`@endian`, `@scale`, `@offset`, `@unit`, `@digits`, `@count_of`, `@length_of`, `@checksum` or `@pairs`";

/// The widest integer whose scaled value encodes back to the same raw value (an `f64` holds 53 bits).
const SCALED_BITS: u32 = 53;

impl Resolver<'_> {
    pub(super) fn annotations(
        &mut self,
        written: &syntax::Field,
        field: &mut Field,
        scope: &Scope,
        site: Site,
    ) {
        // What the field's value is: only one of these can say it.
        let mut meanings: Vec<(&'static str, Place)> = Vec::new();
        if let Some(enumeration) = &written.enumeration {
            meanings.push(("`enum`", enumeration.place));
        }
        if let Some(constant) = &written.constant {
            meanings.push(("a constant", constant.place));
        }
        let mut seen = HashSet::new();
        for annotation in &written.annotations {
            let (name, place) = (annotation.name.text.as_str(), annotation.name.place);
            if !seen.insert(name) {
                self.issues.add(place, format!("a second `@{name}`"));
                continue;
            }
            match name {
                "endian" => field.endian = self.endian(annotation, &field.ty),
                "unit" => field.unit = self.unit(annotation, &field.ty),
                "scale" | "offset" => {
                    let value = self.scaling(annotation, &field.ty);
                    if name == "scale" {
                        field.scale = value;
                    } else {
                        field.offset = value;
                    }
                    if !meanings.iter().any(|(m, _)| *m == "scaling") {
                        meanings.push(("scaling", place));
                    }
                }
                "digits" => {
                    field.digits = self.digits(annotation, &field.ty);
                    meanings.push(("`@digits`", place));
                }
                "count_of" => {
                    field.derived = self.count_of(annotation, scope, site);
                    meanings.push(("`@count_of`", place));
                }
                "length_of" => {
                    field.derived = self.length_of(annotation, scope, site);
                    meanings.push(("`@length_of`", place));
                }
                "checksum" => {
                    field.derived = self.checksum(annotation, &field.ty, scope, site);
                    meanings.push(("`@checksum`", place));
                }
                "pairs" => {
                    field.pairs = self.pairs(annotation);
                    meanings.push(("`@pairs`", place));
                }
                _ => {
                    self.issues.add_expecting(
                        place,
                        format!("unknown annotation `@{name}`"),
                        KNOWN,
                    );
                    continue;
                }
            }
            let computed = matches!(name, "count_of" | "length_of" | "checksum" | "pairs");
            if computed && !matches!(field.ty, Type::Unsigned(_)) {
                self.issues.add_expecting(
                    place,
                    format!("`@{name}` on a field that is not an unsigned integer"),
                    "a field of type `uN`",
                );
            }
        }
        if let [(first, _), (second, place), ..] = meanings.as_slice() {
            self.issues
                .add(*place, format!("{second} cannot be combined with {first}"));
        }
        // What the decoded form leaves out cannot be optional: nobody could tell that it was there.
        let left_out = meanings
            .iter()
            .find(|(m, _)| *m == "a constant" || (m.starts_with("`@") && *m != "`@digits`"));
        if let Some((meaning, place)) = left_out.filter(|_| !matches!(site, Site::Member(_))) {
            self.issues.add_expecting(
                *place,
                format!("{meaning} in a presence map or a chain"),
                "it on a field that is always there, directly in a struct",
            );
        }
    }

    /// The annotation's only argument; `None` when a mistake was recorded.
    pub(super) fn only<'v>(&mut self, annotation: &'v Annotation, form: &str) -> Option<&'v Value> {
        match annotation.arguments.as_slice() {
            [argument] if argument.label.is_none() => Some(&argument.value),
            _ => {
                self.form(annotation, form);
                None
            }
        }
    }

    /// Records that the annotation is not written as `form`, at its first argument if it has one.
    pub(super) fn form(&mut self, annotation: &Annotation, form: &str) {
        let place = annotation
            .arguments
            .first()
            .map_or(annotation.name.place, |a| a.place);
        self.issues.add_expecting(
            place,
            format!("wrong arguments for `@{}`", annotation.name.text),
            format!("`{form}`"),
        );
    }

    fn endian(&mut self, annotation: &Annotation, ty: &Type) -> Option<Endian> {
        let form = "@endian(big)` or `@endian(little)";
        let endian = match self.only(annotation, form)? {
            Value::Word(name) if name.is("big") => Endian::Big,
            Value::Word(name) if name.is("little") => Endian::Little,
            _ => {
                self.form(annotation, form);
                return None;
            }
        };
        let bits = match element(ty) {
            Type::Unsigned(bits) | Type::Signed(bits) | Type::Float(bits) => *bits,
            _ => 0,
        };
        if bits < 16 || !bits.is_multiple_of(8) {
            self.issues.add_expecting(
                annotation.name.place,
                "`@endian` on a field without a byte order",
                "a number (or an array of numbers) of two or more whole bytes",
            );
        }
        Some(endian)
    }

    fn unit(&mut self, annotation: &Annotation, ty: &Type) -> Option<String> {
        let form = "@unit(\"m\")";
        let Value::Text(unit) = self.only(annotation, form)? else {
            self.form(annotation, form);
            return None;
        };
        let number = integer(element(ty)).is_some() || matches!(element(ty), Type::Float(_));
        if !number || unit.is_empty() {
            self.issues.add_expecting(
                annotation.name.place,
                "`@unit` needs a unit, and a field that is a number",
                "a number or an array of numbers",
            );
        }
        Some(unit.clone())
    }

    fn scaling(&mut self, annotation: &Annotation, ty: &Type) -> Option<Ratio> {
        let name = annotation.name.text.as_str();
        let form = format!("@{name}(1 / 128)");
        let Value::Number(value) = self.only(annotation, &form)? else {
            self.form(annotation, &form);
            return None;
        };
        let place = annotation.name.place;
        match integer(ty) {
            Some((bits, _)) if bits <= SCALED_BITS => {}
            _ => self.issues.add_expecting(
                place,
                format!("`@{name}` on a field it cannot scale"),
                format!("an integer of at most {SCALED_BITS} bits"),
            ),
        }
        if name == "scale" && *value == Ratio::whole(0) {
            self.issues.add(place, "a scale of 0 loses the value");
        }
        let held = |part: i128| i64::try_from(part).is_ok();
        if !held(value.numerator()) || !held(value.denominator()) {
            self.issues.add(
                place,
                format!("{value} is too large (numerator and denominator are held in 64 bits)"),
            );
        }
        Some(*value)
    }

    fn digits(&mut self, annotation: &Annotation, ty: &Type) -> Option<Digits> {
        let form = "@digits(octal, 4)";
        let read = match annotation.arguments.as_slice() {
            [base, count] if base.label.is_none() && count.label.is_none() => {
                match (&base.value, &count.value) {
                    (Value::Word(base), Value::Number(count)) => count
                        .as_whole()
                        .and_then(|c| u32::try_from(c).ok())
                        .map(|count| (base, count)),
                    _ => None,
                }
            }
            _ => None,
        };
        let Some((word, count)) = read else {
            self.form(annotation, form);
            return None;
        };
        let (base, bits_each) = match word.text.as_str() {
            "binary" => (2, 1u32),
            "octal" => (8, 3),
            "hex" => (16, 4),
            _ => {
                self.issues.add_expecting(
                    word.place,
                    format!("unknown base `{}`", word.text),
                    "`binary`, `octal` or `hex`",
                );
                return None;
            }
        };
        let needed = bits_each
            .checked_mul(count)
            .filter(|n| (1..=64).contains(n));
        match (ty, needed) {
            (Type::Unsigned(bits), Some(needed)) if *bits == needed => {}
            _ => {
                let expected = needed.map_or("1 to 64 bits of digits".to_owned(), |needed| {
                    format!("a field of type `{}`", shown((needed, false)))
                });
                self.issues.add_expecting(
                    annotation.name.place,
                    format!("{count} {} digits do not fill this field", word.text),
                    expected,
                );
            }
        }
        Some(Digits { base, count })
    }

    fn pairs(&mut self, annotation: &Annotation) -> bool {
        if !annotation.arguments.is_empty() {
            self.form(annotation, "@pairs");
        }
        true
    }
}

/// The type of an array's innermost element, or the type itself.
fn element(ty: &Type) -> &Type {
    match ty {
        Type::Array { element: inner, .. } => element(inner),
        other => other,
    }
}
