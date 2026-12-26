// Copyright (c) 2026 the Sarita project authors

//! Derived fields and what they speak about: `@count_of`, `@length_of`, `@checksum`.

use super::Resolver;
use super::fields::{Entry, Scope, Site};
use crate::model::{Algorithm, Derived, FieldReference, Region, Type};
use crate::syntax::{Annotation, Name, Value};

/// The checksum algorithms.
const ALGORITHMS: [Algorithm; 7] = [
    algorithm("crc16_modbus", 16),
    algorithm("crc16_ccitt_false", 16),
    algorithm("crc16_xmodem", 16),
    algorithm("crc32", 32),
    algorithm("crc32c", 32),
    algorithm("sum8", 8),
    algorithm("xor8", 8),
];

const fn algorithm(name: &'static str, bits: u32) -> Algorithm {
    Algorithm { name, bits }
}

fn reference(name: &Name, entry: &Entry) -> FieldReference {
    FieldReference {
        name: name.text.clone(),
        member: entry.member,
    }
}

impl Resolver<'_> {
    pub(super) fn count_of(
        &mut self,
        annotation: &Annotation,
        scope: &Scope,
        site: Site,
    ) -> Option<Derived> {
        let form = "@count_of(items)";
        let Value::Word(name) = self.only(annotation, form)? else {
            self.form(annotation, form);
            return None;
        };
        let entry = self.later(name, scope, site)?;
        if !entry.array {
            self.issues.add_expecting(
                name.place,
                format!("`{}` has no elements to count", name.text),
                "a field of type `[T]`",
            );
        }
        Some(Derived::Count {
            of: reference(name, &entry),
        })
    }

    pub(super) fn length_of(
        &mut self,
        annotation: &Annotation,
        scope: &Scope,
        site: Site,
    ) -> Option<Derived> {
        let form = "@length_of(self)`, `@length_of(rest)`, `@length_of(field)` or `@length_of(first..last)";
        let of = match self.only(annotation, form)? {
            // In backticks they are fields that happen to have these names.
            Value::Word(name) if name.is("self") => Region::Whole,
            Value::Word(name) if name.is("rest") => Region::Rest,
            Value::Word(name) => {
                let field = reference(name, &self.later(name, scope, site)?);
                Region::Fields {
                    from: field.clone(),
                    to: field,
                }
            }
            Value::Range(from, to) => {
                let first = self.find(from, scope);
                let last = self.later(to, scope, site);
                self.in_order(from, to, first?, last?)?
            }
            _ => {
                self.form(annotation, form);
                return None;
            }
        };
        Some(Derived::Length { of })
    }

    pub(super) fn checksum(
        &mut self,
        annotation: &Annotation,
        ty: &Type,
        scope: &Scope,
        site: Site,
    ) -> Option<Derived> {
        let form = "@checksum(algorithm, of: first..last)";
        let (word, covered) = match annotation.arguments.as_slice() {
            [name, of] if name.label.is_none() && of.label.as_ref().is_some_and(|l| l.is("of")) => {
                match &name.value {
                    Value::Word(word) => (word, &of.value),
                    _ => {
                        self.form(annotation, form);
                        return None;
                    }
                }
            }
            _ => {
                self.form(annotation, form);
                return None;
            }
        };
        let algorithm = ALGORITHMS.into_iter().find(|a| a.name == word.text);
        match algorithm {
            None => {
                let names: Vec<String> =
                    ALGORITHMS.iter().map(|a| format!("`{}`", a.name)).collect();
                self.issues.add_expecting(
                    word.place,
                    format!("unknown checksum algorithm `{}`", word.text),
                    names.join(", "),
                );
            }
            Some(algorithm) if *ty != Type::Unsigned(algorithm.bits) => {
                self.issues.add_expecting(
                    word.place,
                    format!("`{}` does not fit this field", algorithm.name),
                    format!("a field of type `u{}`", algorithm.bits),
                );
            }
            Some(_) => {}
        }
        let (from, to) = match covered {
            Value::Word(name) => (name, name),
            Value::Range(from, to) => (from, to),
            _ => {
                self.form(annotation, form);
                return None;
            }
        };
        let first = self.find(from, scope)?;
        let last = self.find(to, scope)?;
        let covers_itself = matches!(site, Site::Member(own)
            if (first.member..=last.member).contains(&own));
        if covers_itself {
            self.issues
                .add(from.place, "a checksum cannot cover its own field");
        }
        let of = self.in_order(from, to, first, last)?;
        Some(Derived::Checksum {
            algorithm: algorithm?,
            of,
        })
    }

    fn in_order(&mut self, from: &Name, to: &Name, first: Entry, last: Entry) -> Option<Region> {
        if first.member > last.member {
            self.issues.add_expecting(
                from.place,
                format!("`{}` comes after `{}`", from.text, to.text),
                "the first field, then the last",
            );
            return None;
        }
        Some(Region::Fields {
            from: reference(from, &first),
            to: reference(to, &last),
        })
    }

    /// A field declared after the one that measures it, so that its extent is known when it is read.
    fn later(&mut self, name: &Name, scope: &Scope, site: Site) -> Option<Entry> {
        let entry = self.find(name, scope)?;
        if matches!(site, Site::Member(own) if entry.member <= own) {
            self.issues.add_expecting(
                name.place,
                format!("`{}` is not a later field", name.text),
                "a field declared after the one that measures it",
            );
            return None;
        }
        Some(entry)
    }
}
