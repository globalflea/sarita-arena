// Copyright (c) 2026 the Sarita project authors

//! The value of one field.

use serde_json::Value;

use super::super::bits::coding;
use super::super::numbers::{self, from_digits, scaling, whole};
use super::super::{NAN_32, NAN_64};
use super::{EncodeReason, Encoder, Result};
use crate::model::{CodeRange, Encoding, Field, TextEncoding, Type};

impl<'a> Encoder<'a> {
    pub(super) fn ty(&mut self, ty: &'a Type, field: &'a Field, value: &Value) -> Result<()> {
        match ty {
            Type::Unsigned(width) | Type::Signed(width) => {
                let signed = matches!(ty, Type::Signed(_));
                let raw = self.integer(*width, signed, field, value)?;
                // The low bits of the two's complement; `put` takes only `width` of them.
                self.put(*width, field.endian, raw as u64);
                Ok(())
            }
            Type::Bool => match value {
                Value::Bool(value) => {
                    self.put(1, None, u64::from(*value));
                    Ok(())
                }
                _ => Err(self.wrong("true or false", value)),
            },
            Type::Float(width) => {
                let raw = self.float(*width, value)?;
                self.put(*width, field.endian, raw);
                Ok(())
            }
            Type::Bytes(length) => {
                let Value::String(text) = value else {
                    return Err(self.wrong("a string of hexadecimal digits", value));
                };
                let Some(octets) = octets(text) else {
                    let reason = "expected pairs of hexadecimal digits";
                    return Err(self.fail(EncodeReason::Malformed(reason)));
                };
                self.sized(*length, octets.len())?;
                self.octets(&octets);
                Ok(())
            }
            Type::Text { length, encoding } => {
                let Value::String(text) = value else {
                    return Err(self.wrong("a string", value));
                };
                self.text(*length, encoding, text)
            }
            Type::Array { element, count } => {
                let Value::Array(elements) = value else {
                    return Err(self.wrong("an array", value));
                };
                self.enter()?;
                self.arrays += 1;
                self.sized(*count, elements.len())?;
                for (index, value) in elements.iter().enumerate() {
                    self.path.element(index);
                    self.ty(element, field, value)?;
                    self.path.leave();
                }
                self.arrays -= 1;
                self.depth -= 1;
                Ok(())
            }
            Type::Named { index, .. } => self.structure(*index, value),
            // The arm has been chosen before; an arm is no choice itself.
            Type::Match { .. } => Err(self.fail(EncodeReason::NoArm(String::new()))),
        }
    }

    fn text(&mut self, length: u64, encoding: &TextEncoding, text: &str) -> Result<()> {
        let codes = match encoding {
            TextEncoding::Declared { index, .. } => self.protocol.encodings.get(*index),
            _ => None,
        };
        if let Some(codes) = codes {
            let order = coding(self.order(None), codes.bits);
            self.sized(Some(length), text.chars().count())?;
            for c in text.chars() {
                let Some(code) = code(codes, c) else {
                    let reason = "a character is not in the encoding";
                    return Err(self.fail(EncodeReason::Malformed(reason)));
                };
                self.put(codes.bits, Some(order.endian), code.into());
            }
            return Ok(());
        }
        if matches!(encoding, TextEncoding::Ascii) && !text.is_ascii() {
            let reason = "a character is not ASCII";
            return Err(self.fail(EncodeReason::Malformed(reason)));
        }
        self.sized(Some(length), text.len())?;
        self.octets(text.as_bytes());
        Ok(())
    }

    /// The raw value of an integer: from its digits, its scaled value, its name or as it is.
    pub(super) fn integer(
        &self,
        width: u32,
        signed: bool,
        field: &Field,
        value: &Value,
    ) -> Result<i128> {
        if let Some(digits) = field.digits {
            let Value::String(text) = value else {
                return Err(self.wrong("a string of digits", value));
            };
            let reason = EncodeReason::Digits {
                count: digits.count,
                base: digits.base,
            };
            return from_digits(digits, text).ok_or_else(|| self.fail(reason));
        }
        let scaling = scaling(field);
        let number = match value {
            Value::Number(number) => match scaling {
                Some(scaling) => numbers::raw(scaling, number),
                None => whole(number),
            },
            _ if scaling.is_some() => return Err(self.wrong("a number", value)),
            Value::String(name) if !field.enumeration.is_empty() => {
                let found = field.enumeration.iter().find(|e| e.name == *name);
                let unknown = || self.fail(EncodeReason::UnknownName(name.clone()));
                Some(found.ok_or_else(unknown)?.value)
            }
            _ if field.enumeration.is_empty() => return Err(self.wrong("a whole number", value)),
            _ => return Err(self.wrong("a name or a whole number", value)),
        };
        let (lowest, highest) = if signed {
            (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1)
        } else {
            (0, (1i128 << width) - 1)
        };
        let Some(number) = number.filter(|n| (lowest..=highest).contains(n)) else {
            let ty = format!("{}{width}", if signed { 'i' } else { 'u' });
            if let (Some(scaling), Value::Number(given)) = (scaling, value) {
                let misfit = numbers::misfit(scaling, given, ty, (lowest, highest));
                return Err(self.fail(EncodeReason::ScaledDoesNotFit(Box::new(misfit))));
            }
            let value = value.to_string();
            return Err(self.fail(EncodeReason::DoesNotFit { value, ty }));
        };
        Ok(number)
    }

    fn float(&self, width: u32, value: &Value) -> Result<u64> {
        let expected = "a number, \"NaN\", \"Infinity\" or \"-Infinity\"";
        let number = match value {
            Value::Number(number) => number.as_f64(),
            Value::String(text) => match text.as_str() {
                "NaN" if width == 32 => return Ok(NAN_32.into()),
                "NaN" => return Ok(NAN_64),
                "Infinity" => Some(f64::INFINITY),
                "-Infinity" => Some(f64::NEG_INFINITY),
                _ => {
                    let raw = nan(width, text);
                    return raw.ok_or_else(|| self.wrong(expected, value));
                }
            },
            _ => None,
        };
        let number = number.ok_or_else(|| self.wrong(expected, value))?;
        if width == 64 {
            return Ok(number.to_bits());
        }
        #[allow(clippy::cast_possible_truncation)] // the nearest number is what is wanted
        let narrow = number as f32;
        if narrow.is_infinite() && number.is_finite() {
            return Err(self.fail(EncodeReason::DoesNotFit {
                value: value.to_string(),
                ty: "f32".to_owned(),
            }));
        }
        Ok(narrow.to_bits().into())
    }

    fn sized(&self, expected: Option<u64>, found: usize) -> Result<()> {
        let found = found as u64;
        match expected {
            Some(expected) if expected != found => {
                Err(self.fail(EncodeReason::WrongSize { expected, found }))
            }
            _ => Ok(()),
        }
    }

    fn octets(&mut self, octets: &[u8]) {
        if self.position.is_multiple_of(8) {
            // Every position before this one has been written, so the bytes end here.
            self.bytes.extend_from_slice(octets);
            self.position += octets.len() * 8;
        } else {
            octets.iter().for_each(|o| self.put(8, None, (*o).into()));
        }
    }
}

/// The bits of `NaN:` and their hexadecimal digits.
fn nan(width: u32, text: &str) -> Option<u64> {
    let digits = text.strip_prefix("NaN:")?;
    let raw = u64::from_str_radix(digits, 16).ok()?;
    let is = if width == 32 {
        f32::from_bits(u32::try_from(raw).ok()?).is_nan()
    } else {
        f64::from_bits(raw).is_nan()
    };
    is.then_some(raw)
}

fn octets(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u32>> = text.chars().map(|c| c.to_digit(16)).collect();
    let pairs = digits?;
    if !pairs.len().is_multiple_of(2) {
        return None;
    }
    let pair = |p: &[u32; 2]| p.iter().fold(0, |value, digit| value * 16 + *digit as u8);
    Some(pairs.as_chunks::<2>().0.iter().map(pair).collect())
}

/// The code of a character.
fn code(encoding: &Encoding, c: char) -> Option<u32> {
    let place = |r: &CodeRange| {
        let steps = u32::from(c).checked_sub(u32::from(r.first))?;
        (steps <= r.to - r.from).then_some(r.from + steps)
    };
    encoding.codes.iter().find_map(place)
}
