// Copyright (c) 2026 the Sarita project authors

//! The value of one field.

use serde_json::Value;

use super::super::bits::{coding, get};
use super::super::numbers::{self, digits, scaled, scaling};
use super::super::{NAN_32, NAN_64, encode, hexadecimal, integer, size};
use super::{DecodeReason, Decoder, Limit, Result};
use crate::model::{Encoding, Field, TextEncoding, Type};

impl<'a> Decoder<'a> {
    pub(super) fn ty(
        &mut self,
        ty: &'a Type,
        field: &'a Field,
        count: Option<usize>,
        limit: Limit,
    ) -> Result<Value> {
        let position = self.position;
        match ty {
            Type::Unsigned(width) => {
                let raw = self.number(*width, field.endian, limit)?;
                Ok(match field.digits {
                    Some(shown) => {
                        self.raw = raw.into();
                        Value::from(digits(shown, raw))
                    }
                    None => self.integer(field, raw.into(), position),
                })
            }
            Type::Signed(width) => {
                let raw = i128::from(self.number(*width, field.endian, limit)?);
                let negative = (raw >> (width - 1)) & 1 == 1;
                let value = if negative { raw - (1 << width) } else { raw };
                Ok(self.integer(field, value, position))
            }
            Type::Bool => {
                self.raw = self.number(1, None, limit)?.into();
                Ok(Value::from(self.raw == 1))
            }
            Type::Float(width) => Ok(float(*width, self.number(*width, field.endian, limit)?)),
            Type::Bytes(length) => {
                let left = limit.end - position;
                let length = match length {
                    Some(length) => size(*length),
                    None if left.is_multiple_of(8) => left / 8,
                    None => return Err(self.fail(position, DecodeReason::NotWhole)),
                };
                Ok(Value::from(hexadecimal(&self.octets(length, limit)?)))
            }
            Type::Text { length, encoding } => self.text(size(*length), encoding, limit),
            Type::Array {
                element,
                count: fixed,
            } => self.array(element, field, *fixed, count, limit),
            Type::Named { index, .. } => self.structure(*index, limit),
            // The arm has been chosen before; an arm is no choice itself.
            Type::Match { .. } => Err(self.fail(position, DecodeReason::NoArm(String::new()))),
        }
    }

    fn array(
        &mut self,
        element: &'a Type,
        field: &'a Field,
        fixed: Option<u64>,
        claim: Option<usize>,
        limit: Limit,
    ) -> Result<Value> {
        self.enter()?;
        self.arrays += 1;
        let start = self.position;
        let stated = claim.and_then(|c| self.claims.get(c)).map(|c| c.stated);
        let count = stated.or(fixed);
        let mut elements = Vec::new();
        while count.map_or(self.position < limit.end, |c| (elements.len() as u64) < c) {
            self.path.element(elements.len());
            let value = self.ty(element, field, None, limit);
            let value = value.map_err(|error| match (claim, &error.reason) {
                (Some(claim), DecodeReason::RanOut { .. }) => self.miscounted(
                    claim,
                    format!("the bytes end in element {}", elements.len()),
                ),
                _ => error,
            })?;
            self.path.leave();
            elements.push(value);
        }
        if let Some(claim) = claim {
            self.counted = Some((claim, self.position));
        }
        self.arrays -= 1;
        self.leave(start)?;
        Ok(Value::Array(elements))
    }

    /// Checks a constant, bit by bit.
    pub(super) fn constant(
        &self,
        field: &Field,
        position: usize,
        expected: &Value,
        found: &Value,
    ) -> Result<()> {
        let same = encode::field_at(self.protocol, field, expected, position % 8)
            .is_ok_and(|bytes| self.same(&bytes, position));
        if same {
            return Ok(());
        }
        let reason = DecodeReason::Constant {
            expected: expected.to_string(),
            found: found.to_string(),
        };
        Err(self.fail(position, reason))
    }

    /// Whether the bits from `position` up to here are those of `bytes`, which start in the same bit of a byte.
    fn same(&self, bytes: &[u8], position: usize) -> bool {
        let (first, offset) = (position / 8, position % 8);
        let order = self.order(None);
        (0..self.position - position).all(|bit| {
            get(self.bytes, order, first * 8 + offset + bit, 1)
                == get(bytes, order, offset + bit, 1)
        })
    }

    /// An integer as its field shows it: scaled, by its name or as it is.
    fn integer(&mut self, field: &Field, raw: i128, position: usize) -> Value {
        self.raw = raw;
        if let Some(scaling) = scaling(field) {
            let value = scaled(scaling, raw);
            let back = value.as_number().and_then(|n| numbers::raw(scaling, n));
            if back != Some(raw) {
                let text = format!("the scaled value does not tell the raw value {raw}");
                self.note(position, text);
            }
            return value;
        }
        let name = field.enumeration.iter().find(|e| e.value == raw);
        name.map_or_else(|| integer(raw), |e| Value::from(e.name.as_str()))
    }

    fn text(&mut self, length: usize, encoding: &TextEncoding, limit: Limit) -> Result<Value> {
        let position = self.position;
        if let TextEncoding::Declared { index, .. } = encoding {
            let codes = self.protocol.encodings.get(*index);
            return self.coded(length, codes, limit);
        }
        let octets = self.octets(length, limit)?;
        let (wrong, name) = match encoding {
            TextEncoding::Utf8 => {
                let error = std::str::from_utf8(&octets).err();
                (error.map(|e| e.valid_up_to()), "UTF-8")
            }
            _ => (octets.iter().position(|b| !b.is_ascii()), "ASCII"),
        };
        match wrong {
            None => Ok(Value::from(String::from_utf8_lossy(&octets))),
            Some(at) => {
                let reason = format!("character {at} is not {name}");
                Err(self.fail(position + at * 8, DecodeReason::OutOfRange(reason)))
            }
        }
    }

    /// A text in a declared encoding.
    fn coded(&mut self, length: usize, codes: Option<&Encoding>, limit: Limit) -> Result<Value> {
        let mut text = String::new();
        let bits = codes.map_or(8, |c| c.bits);
        let start = self.advance(length.saturating_mul(bits as usize), limit)?;
        let order = coding(self.order(None), bits);
        for at in 0..length {
            let position = start + at * bits as usize;
            let code = get(self.bytes, order, position, bits);
            let Some(c) = codes.and_then(|c| character(c, code)) else {
                let reason =
                    format!("character {at} has the code {code}, which the encoding lacks");
                return Err(self.fail(position, DecodeReason::OutOfRange(reason)));
            };
            text.push(c);
        }
        Ok(Value::from(text))
    }
}

/// A floating-point number by its bits; see the module's documentation for those that JSON does not have.
fn float(width: u32, raw: u64) -> Value {
    let (value, usual) = if width == 32 {
        let raw = raw as u32;
        (f64::from(f32::from_bits(raw)), raw == NAN_32)
    } else {
        (f64::from_bits(raw), raw == NAN_64)
    };
    if value.is_nan() {
        return Value::from(if usual {
            "NaN".to_owned()
        } else {
            format!("NaN:{raw:0digits$x}", digits = width as usize / 4)
        });
    }
    if value.is_infinite() {
        return Value::from(if value > 0.0 { "Infinity" } else { "-Infinity" });
    }
    Value::from(value)
}

/// The character of a code.
fn character(encoding: &Encoding, code: u64) -> Option<char> {
    let code = u32::try_from(code).ok()?;
    let range = encoding
        .codes
        .iter()
        .find(|r| (r.from..=r.to).contains(&code))?;
    char::from_u32(u32::from(range.first).checked_add(code - range.from)?)
}
