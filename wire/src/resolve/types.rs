// Copyright (c) 2026 the Sarita project authors

//! Types: primitive ones by their name, declared ones looked up.

use super::Resolver;
use super::fields::{Scope, Site};
use crate::limits;
use crate::model::{TextEncoding, Type};
use crate::syntax::{self, Name, Number, TypeKind};

/// The digits of `u16` or `i7`: the width as a number (0 when there are too many digits).
pub(super) fn integer_width(name: &str) -> Option<u32> {
    let digits = name.strip_prefix(['u', 'i'])?;
    let all_digits = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    all_digits.then(|| digits.parse().unwrap_or(0))
}

/// Whether `value` fits an integer of `bits`.
pub(super) fn fits(value: i128, bits: u32, signed: bool) -> bool {
    let range = 1i128.checked_shl(bits).unwrap_or(0);
    if signed {
        let half = range / 2;
        (half.saturating_neg()..half).contains(&value)
    } else {
        (0..range).contains(&value)
    }
}

/// The width and signedness of an integer type.
pub(super) fn integer(ty: &Type) -> Option<(u32, bool)> {
    match ty {
        Type::Unsigned(bits) => Some((*bits, false)),
        Type::Signed(bits) => Some((*bits, true)),
        _ => None,
    }
}

/// `u16` as written, for messages.
pub(super) fn shown((bits, signed): (u32, bool)) -> String {
    format!("{}{bits}", if signed { 'i' } else { 'u' })
}

impl Resolver<'_> {
    /// The type, or `None` when a mistake was recorded.
    pub(super) fn type_of(
        &mut self,
        written: &syntax::Type,
        scope: &Scope,
        site: Site,
    ) -> Option<Type> {
        match &written.kind {
            TypeKind::Named(name) => self.named(name),
            TypeKind::Bytes(None) => Some(Type::Bytes(None)),
            TypeKind::Bytes(Some(length)) => {
                Some(Type::Bytes(Some(self.count(length, "a number of bytes")?)))
            }
            TypeKind::Text(length, encoding) => {
                let length = self.count(length, "a number of characters");
                let encoding = match encoding {
                    None => Some(TextEncoding::Ascii),
                    Some(name) => self.text_encoding(name),
                };
                Some(Type::Text {
                    length: length?,
                    encoding: encoding?,
                })
            }
            TypeKind::Array(element, count) => {
                let element = self.type_of(element, scope, site);
                let count = match count {
                    None => None,
                    Some(count) => Some(self.count(count, "a number of elements")?),
                };
                Some(Type::Array {
                    element: Box::new(element?),
                    count,
                })
            }
            TypeKind::Match(choice) => self.choice(choice, written.place, scope, site),
        }
    }

    fn named(&mut self, name: &Name) -> Option<Type> {
        if !name.quoted {
            match name.text.as_str() {
                "bool" => return Some(Type::Bool),
                "f32" => return Some(Type::Float(32)),
                "f64" => return Some(Type::Float(64)),
                _ => {}
            }
            if let Some(bits) = integer_width(&name.text) {
                if !(1..=64).contains(&bits) {
                    self.issues.add_expecting(
                        name.place,
                        format!("the width of `{}` is out of range", name.text),
                        "1 to 64 bits",
                    );
                    return None;
                }
                let signed = name.text.starts_with('i');
                return Some(if signed {
                    Type::Signed(bits)
                } else {
                    Type::Unsigned(bits)
                });
            }
        }
        if let Some(index) = self.types.get(name.text.as_str()) {
            return Some(Type::Named {
                name: name.text.clone(),
                index: *index,
            });
        }
        if self.encoding_names.contains_key(name.text.as_str()) {
            self.issues.add_expecting(
                name.place,
                format!("`{}` is an encoding, not a type", name.text),
                format!("`text(length, {})`", name.text),
            );
        } else {
            self.issues.add_expecting(
                name.place,
                format!("unknown type `{}`", name.text),
                "a primitive type (`u1` to `u64`, `i1` to `i64`, `bool`, `f32`, `f64`, `bytes`, `text(n)`) or a declared one",
            );
        }
        None
    }

    fn text_encoding(&mut self, name: &Name) -> Option<TextEncoding> {
        if let Some(index) = self.encoding_names.get(name.text.as_str()) {
            return Some(TextEncoding::Declared {
                name: name.text.clone(),
                index: *index,
            });
        }
        match name.text.as_str() {
            "ascii" => Some(TextEncoding::Ascii),
            "utf8" => Some(TextEncoding::Utf8),
            other => {
                self.issues.add_expecting(
                    name.place,
                    format!("unknown encoding `{other}`"),
                    "`ascii`, `utf8` or a declared encoding",
                );
                None
            }
        }
    }

    /// A fixed count or length: 1 to [`limits::FIXED_COUNT`].
    fn count(&mut self, number: &Number, what: &str) -> Option<u64> {
        let count = number
            .value
            .as_whole()
            .and_then(|v| u64::try_from(v).ok())
            .filter(|v| (1..=limits::FIXED_COUNT).contains(v));
        if count.is_none() {
            self.issues.add_expecting(
                number.place,
                format!("{} is not {what}", number.value),
                format!("a whole number from 1 to {}", limits::FIXED_COUNT),
            );
        }
        count
    }
}
