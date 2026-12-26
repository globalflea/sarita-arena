// Copyright (c) 2026 the Sarita project authors

//! How a raw number is shown: scaled (`@scale`, `@offset`) or as digits (`@digits`), and back.

use serde_json::{Number, Value};

use super::error::Misfit;
use super::integer;
use crate::model::{Digits, Field};
use crate::ratio::Ratio;

/// How far the estimate of a raw value can be from the one that was decoded, from rounding.
const NEAR: i128 = 4;

/// The factor and the offset of a scaled field.
pub(super) fn scaling(field: &Field) -> Option<(Ratio, Ratio)> {
    if field.scale.is_none() && field.offset.is_none() {
        return None;
    }
    let scale = field.scale.unwrap_or(Ratio::whole(1));
    Some((scale, field.offset.unwrap_or(Ratio::whole(0))))
}

/// raw × scale + offset: a whole number when both are whole, a floating-point number otherwise.
pub(super) fn scaled((scale, offset): (Ratio, Ratio), raw: i128) -> Value {
    let exact = scale
        .times(Ratio::whole(raw))
        .and_then(|value| value.plus(offset));
    if let (Some(exact), Some(_), Some(_)) = (exact, scale.as_whole(), offset.as_whole())
        && let Some(whole) = exact.as_whole()
        && (i64::try_from(whole).is_ok() || u64::try_from(whole).is_ok())
    {
        return integer(whole);
    }
    Value::from(exact.map_or_else(
        || scale.nearest() * raw as f64 + offset.nearest(),
        Ratio::nearest,
    ))
}

/// The raw value nearest to a scaled one; of a decoded value the one it came from, as far as it can be told.
pub(super) fn raw(scaling: (Ratio, Ratio), number: &Number) -> Option<i128> {
    let (scale, offset) = scaling;
    let value = number.as_f64()?;
    let nearest = match steps(scaling, number) {
        Some(steps) => rounded(steps),
        None => ((value - offset.nearest()) / scale.nearest()).round() as i128, // far too large ones do not fit any field
    };
    let same = |raw: &i128| scaled(scaling, *raw).as_f64() == Some(value);
    let around = (0..=NEAR).flat_map(|n| [nearest.saturating_sub(n), nearest.saturating_add(n)]);
    Some(around.into_iter().find(same).unwrap_or(nearest))
}

/// (value - offset) / scale, exactly; `None` when its parts are too large.
fn steps((scale, offset): (Ratio, Ratio), number: &Number) -> Option<Ratio> {
    let exact = match whole(number) {
        Some(whole) => Ratio::whole(whole),
        None => ratio(number.as_f64()?)?,
    };
    exact.minus(offset)?.times(scale.inverse()?)
}

/// Why a scaled field of the type `ty`, whose raw values are `lowest` to `highest`, cannot hold `number`.
pub(super) fn misfit(
    scaling: (Ratio, Ratio),
    number: &Number,
    ty: String,
    (lowest, highest): (i128, i128),
) -> Misfit {
    let (scale, offset) = scaling;
    // A floating-point number this large was cut off when it was made whole.
    let small = number.as_f64().is_some_and(|v| v.abs() < 1e38);
    let raw = steps(scaling, number).filter(|_| small);
    let mut said = Vec::new();
    if scale != Ratio::whole(1) {
        said.push(format!("scale {}", fraction(scale)));
    }
    if offset != Ratio::whole(0) || said.is_empty() {
        said.push(format!("offset {}", fraction(offset)));
    }
    let end = |raw: i128| {
        let exact = scale.times(Ratio::whole(raw)).and_then(|v| v.plus(offset));
        exact.map_or_else(|| scaled(scaling, raw).to_string(), decimal)
    };
    let (mut least, mut greatest) = (end(lowest), end(highest));
    if scale.numerator() < 0 {
        std::mem::swap(&mut least, &mut greatest);
    }
    Misfit {
        value: number.to_string(),
        raw: raw.and_then(|_| self::raw(scaling, number)),
        scaling: said.join(", "),
        ty,
        lowest: least,
        highest: greatest,
    }
}

/// `1/10`, or a whole number.
fn fraction(ratio: Ratio) -> String {
    match ratio.as_whole() {
        Some(whole) => whole.to_string(),
        None => format!("{}/{}", ratio.numerator(), ratio.denominator()),
    }
}

/// An exact number as a decimal one, or as a fraction when its decimals never end (or are very many).
fn decimal(ratio: Ratio) -> String {
    const MOST: usize = 30;
    let denominator = ratio.denominator().unsigned_abs();
    let above = ratio.numerator().unsigned_abs();
    let (whole, mut rest) = (above / denominator, above % denominator);
    let mut decimals = String::new();
    while rest != 0 {
        let Some(ten) = rest.checked_mul(10).filter(|_| decimals.len() < MOST) else {
            return fraction(ratio);
        };
        decimals.push_str(&(ten / denominator).to_string());
        rest = ten % denominator;
    }
    let sign = if ratio.numerator() < 0 { "-" } else { "" };
    let point = if decimals.is_empty() { "" } else { "." };
    format!("{sign}{whole}{point}{decimals}")
}

/// A JSON number that is whole (`5`, `5.0`).
pub(super) fn whole(number: &Number) -> Option<i128> {
    if let Some(value) = number.as_u64() {
        return Some(value.into());
    }
    if let Some(value) = number.as_i64() {
        return Some(value.into());
    }
    let value = number.as_f64()?;
    // whole; far too large ones saturate and do not fit any field
    (value.fract() == 0.0).then_some(value as i128)
}

/// The digits of a raw value.
pub(super) fn digits(digits: Digits, raw: u64) -> String {
    let count = digits.count as usize;
    match digits.base {
        2 => format!("{raw:0count$b}"),
        8 => format!("{raw:0count$o}"),
        _ => format!("{raw:0count$x}"),
    }
}

/// The raw value of exactly so many digits.
pub(super) fn from_digits(digits: Digits, text: &str) -> Option<i128> {
    let right = text.chars().count() == digits.count as usize
        && text.chars().all(|c| c.is_digit(digits.base));
    let raw = right.then(|| u64::from_str_radix(text, digits.base).ok())?;
    raw.map(i128::from)
}

/// The nearest whole number, halves away from zero.
fn rounded(ratio: Ratio) -> i128 {
    let (numerator, denominator) = (ratio.numerator(), ratio.denominator());
    let (quotient, rest) = (numerator / denominator, numerator % denominator);
    if rest.unsigned_abs() >= denominator.unsigned_abs().div_ceil(2) && rest != 0 {
        quotient.saturating_add(numerator.signum())
    } else {
        quotient
    }
}

/// A finite floating-point number, exactly, unless its parts are too large.
fn ratio(value: f64) -> Option<Ratio> {
    let bits = value.to_bits();
    let exponent = i32::try_from((bits >> 52) & 0x7ff).ok()?;
    let fraction = i128::from(bits & ((1 << 52) - 1));
    if exponent == 0 || exponent == 0x7ff {
        return (value == 0.0).then_some(Ratio::whole(0));
    }
    let mantissa = (fraction | (1 << 52)) * if value < 0.0 { -1 } else { 1 };
    let power = Ratio::whole(2).power(Ratio::whole((exponent - 1075).into()))?;
    Ratio::whole(mantissa).times(power)
}
