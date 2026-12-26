// Copyright (c) 2026 the Sarita project authors

//! Numbers, texts and bytes of a description in the terms of a form.

use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::{constant, shown};
use sarita_arena_wire::model::{self, Derived, Encoding, Region, TextEncoding, Type};
use serde_json::{Value as Json, json};

use super::super::field::Field;
use super::super::shortened;

/// The lowest and the highest raw value of an integer or a flag.
pub(super) fn range(ty: &Type) -> Option<(i128, i128)> {
    match ty {
        Type::Unsigned(bits) => Some((0, 1i128.checked_shl(*bits)?.checked_sub(1)?)),
        Type::Signed(bits) => {
            let half = 1i128.checked_shl(bits.checked_sub(1)?)?;
            Some((half.checked_neg()?, half.checked_sub(1)?))
        }
        Type::Bool => Some((0, 1)),
        _ => None,
    }
}

/// Fills in a type that holds no others.
pub(super) fn simple(protocol: &Protocol, one: &model::Field, ty: &Type, field: &mut Field) {
    let kind = match ty {
        Type::Unsigned(_) | Type::Signed(_) => {
            integer(one, ty, field);
            return;
        }
        Type::Bool => "boolean",
        Type::Float(bits) => {
            field.put("format", if *bits == 32 { "float" } else { "double" });
            "number"
        }
        Type::Bytes(length) => {
            field.put("format", "hex");
            field.put("pattern", "^([0-9a-fA-F]{2})*$");
            if let Some(length) = length {
                let digits = length.saturating_mul(2);
                field.put("minLength", digits);
                field.put("maxLength", digits);
            }
            "string"
        }
        Type::Text { length, encoding } => {
            text(protocol, *length, encoding, field);
            "string"
        }
        _ => "any",
    };
    field.kind = kind.to_owned();
    if let Some(unit) = &one.unit {
        field.put("unit", unit.as_str());
    }
}

fn integer(one: &model::Field, ty: &Type, field: &mut Field) {
    if let Some(unit) = &one.unit {
        field.put("unit", unit.as_str());
    }
    if let Some(digits) = one.digits {
        let (format, class) = match digits.base {
            2 => ("binary", "[01]"),
            8 => ("octal", "[0-7]"),
            _ => ("hexadecimal", "[0-9a-fA-F]"),
        };
        field.kind = "string".to_owned();
        field.put("format", format);
        field.put("pattern", format!("^{class}{{{}}}$", digits.count));
        field.put("minLength", digits.count);
        field.put("maxLength", digits.count);
        return;
    }
    let scaled = one.scale.is_some() || one.offset.is_some();
    let whole = |ratio: Option<sarita_arena_wire::Ratio>| {
        ratio.is_none_or(|ratio| ratio.as_whole().is_some())
    };
    let is_whole = whole(one.scale) && whole(one.offset);
    field.kind = if is_whole { "integer" } else { "number" }.to_owned();
    if let Some((lowest, highest)) = range(ty) {
        // Without its names: the ends of the range are numbers.
        let unnamed = model::Field {
            enumeration: Vec::new(),
            ..one.clone()
        };
        let (mut least, mut most) = (shown(&unnamed, lowest), shown(&unnamed, highest));
        if one.scale.is_some_and(|scale| scale.numerator() < 0) {
            std::mem::swap(&mut least, &mut most);
        }
        field.put("minimum", least);
        field.put("maximum", most);
    }
    if let Some(scale) = one.scale.filter(|_| scaled) {
        #[allow(clippy::cast_precision_loss)] // shown to people; the codec has the exact one
        let step = scale.numerator().unsigned_abs() as f64 / scale.denominator() as f64;
        field.put("step", step);
    }
    if !one.enumeration.is_empty() && !scaled {
        let values = one.enumeration.iter().map(|named| {
            let mut value = json!({ "value": named.name, "code": shown_code(named.value) });
            if let (Some(text), Some(object)) = (&named.documentation, value.as_object_mut()) {
                object.insert("description".to_owned(), json!(shortened(text)));
            }
            value
        });
        field.put("enum", values.collect::<Vec<_>>());
        // Any other number of the range can be sent too.
        field.put("enumOpen", true);
    }
}

/// A raw value: every one of a field fits 64 bits.
pub(super) fn shown_code(raw: i128) -> Json {
    let wide = || u64::try_from(raw).map_or_else(|_| json!(raw.to_string()), |n| json!(n));
    i64::try_from(raw).map_or_else(|_| wide(), |n| json!(n))
}

fn text(protocol: &Protocol, length: u64, encoding: &TextEncoding, field: &mut Field) {
    let format = match encoding {
        TextEncoding::Utf8 => {
            // Its length counts bytes, which a number of characters does not say.
            field.put("format", "utf-8");
            field.put("byteLength", length);
            field.put("maxLength", length);
            return;
        }
        TextEncoding::Ascii => "ascii",
        TextEncoding::Declared { name, index } => {
            if let Some(encoding) = protocol.encodings.get(*index) {
                field.put(
                    "pattern",
                    format!("^[{}]{{{length}}}$", characters(encoding)),
                );
            }
            name
        }
    };
    field.put("format", format);
    field.put("minLength", length);
    field.put("maxLength", length);
}

/// The characters of an encoding as the inside of a character class (of the first 100 ranges).
fn characters(encoding: &Encoding) -> String {
    let mut class = String::new();
    let add = |class: &mut String, c: char| {
        if c.is_ascii_punctuation() {
            class.push('\\');
        }
        class.push(c);
    };
    for range in encoding.codes.iter().take(100) {
        let steps = range.to.saturating_sub(range.from);
        let last = u32::from(range.first).checked_add(steps);
        add(&mut class, range.first);
        if steps > 0
            && let Some(last) = last.and_then(char::from_u32)
        {
            class.push('-');
            add(&mut class, last);
        }
    }
    class
}

/// What a field is computed from, or its constant: shown, not edited.
pub(super) fn derived(one: &model::Field) -> Option<Json> {
    if let Some(value) = &one.constant {
        return Some(json!({ "kind": "constant", "value": constant(value) }));
    }
    let region = |region: &Region| match region {
        Region::Whole => "self".to_owned(),
        Region::Rest => "rest".to_owned(),
        Region::Fields { from, to } if from == to => from.name.clone(),
        Region::Fields { from, to } => format!("{}..{}", from.name, to.name),
    };
    Some(match one.derived.as_ref()? {
        Derived::Count { of } => json!({ "kind": "count", "of": of.name }),
        Derived::Length { of } => json!({ "kind": "length", "of": region(of) }),
        Derived::Checksum { algorithm, of } => {
            json!({ "kind": "checksum", "algorithm": algorithm.name, "of": region(of) })
        }
    })
}
