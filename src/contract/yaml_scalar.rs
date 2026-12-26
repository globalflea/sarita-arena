// Copyright (c) 2026 the Sarita project authors
//
// Derived from Yams, its resolver and its constructors of scalars (https://github.com/jpsim/Yams),
// Copyright (c) 2016 JP Simard.
// MIT (LICENSES/yams.txt).
// Changed: ported from Swift to Rust; booleans are true and false only, dates stay text, too large numbers too.
//
// Derived from PyYAML, lib/yaml/resolver.py (https://github.com/yaml/pyyaml),
// Copyright (c) 2017-2021 Ingy döt Net
// Copyright (c) 2006-2016 Kirill Simonov
// MIT (LICENSES/pyyaml.txt).
// Changed: ported from Python to Swift by Yams, and from Swift to Rust here.

//! The type of a YAML scalar, as Swift reads contracts (Yams with its default resolver, booleans narrowed to
//! `true`/`false` and timestamps removed): plain `true`/`false` are booleans (`yes`, `no`, `on`, `off` stay
//! strings), `~`/`null`/empty are null, integers and reals in YAML 1.1's forms (`0x1F`, `0o17`, `017`, `1_000`,
//! `1:30`, `.inf`), dates stay strings, and quoted or block scalars are always strings. Unlike Swift (whose
//! sexagesimal arithmetic traps on overflow), a number too large for its type is kept as a string.

use std::sync::LazyLock;

use regex::Regex;

use crate::value::Value;

/// Why a scalar is quoted or not, as the parser reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    /// A plain scalar: typed by its text.
    Plain,
    /// Quoted, literal or folded: a string unless tagged.
    Other,
}

fn rule(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

static BOOL: LazyLock<Option<Regex>> =
    LazyLock::new(|| rule(r"^(?:true|True|TRUE|false|False|FALSE)$"));
static INT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    rule(
        r"^(?:[-+]?0b[0-1_]+|[-+]?0o?[0-7_]+|[-+]?(?:0|[1-9][0-9_]*)|[-+]?0x[0-9a-fA-F_]+|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+)$",
    )
});
static FLOAT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    rule(
        r"^(?:[-+]?(?:[0-9][0-9_]*)(?:\.[0-9_]*)?(?:[eE][-+]?[0-9]+)?|\.[0-9_]+(?:[eE][-+][0-9]+)?|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN))$",
    )
});
static NULL: LazyLock<Option<Regex>> = LazyLock::new(|| rule(r"^(?:~|null|Null|NULL|)$"));

fn matches(rule: &LazyLock<Option<Regex>>, text: &str) -> bool {
    rule.as_ref().is_some_and(|r| r.is_match(text))
}

/// The value of a scalar with `text`, `style` and the suffix of an explicit core-schema tag (`str`, `int`, …),
/// if it has one; another explicit tag makes a string.
pub(crate) fn scalar(text: &str, style: Style, tag: Option<Option<&str>>) -> Value {
    let kind = match tag {
        Some(Some(core)) => core,
        Some(None) => "str",
        None if style == Style::Other => "str",
        None if matches(&BOOL, text) => "bool",
        None if matches(&INT, text) => "int",
        None if matches(&FLOAT, text) => "float",
        None if matches(&NULL, text) => "null",
        None => "str",
    };
    let plain = style == Style::Plain;
    let typed = match kind {
        "null" => Some(Value::Null),
        "bool" => boolean(text).map(Value::Boolean),
        "int" if plain => integer(text).map(Value::Integer),
        "float" if plain => real(text).map(Value::Real),
        _ => None,
    };
    typed.unwrap_or_else(|| Value::String(text.to_owned()))
}

fn boolean(text: &str) -> Option<bool> {
    match text.to_lowercase().as_str() {
        "true" | "yes" | "on" => Some(true),
        "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Yams's `Int.construct`: underscores dropped, a sign, then `0x`, `0b`, `0o` or `0` (octal) prefixes, `a:b`
/// sexagesimal, or decimal.
fn integer(text: &str) -> Option<i64> {
    let digits = text.replace('_', "");
    if digits == "0" {
        return Some(0);
    }
    let negative = digits.starts_with('-');
    let signed = negative || digits.starts_with('+');
    let rest = if signed { digits.get(1..)? } else { &digits };
    let sign = if negative { "-" } else { "" };
    for (prefix, radix) in [("0x", 16), ("0b", 2), ("0o", 8), ("0", 8)] {
        if let Some(number) = rest.strip_prefix(prefix) {
            return i64::from_str_radix(&format!("{sign}{number}"), radix).ok();
        }
    }
    if rest.contains(':') {
        let mut value: i64 = 0;
        for part in rest.split(':') {
            value = value
                .checked_mul(60)?
                .checked_add(part.parse::<i64>().ok()?)?;
        }
        return if negative {
            value.checked_neg()
        } else {
            Some(value)
        };
    }
    digits.parse().ok()
}

/// Yams's `Double.construct`: `.inf`, `.nan`, sexagesimal, or a decimal real (underscores dropped).
fn real(text: &str) -> Option<f64> {
    match text.to_lowercase().as_str() {
        ".inf" | "+.inf" => return Some(f64::INFINITY),
        "-.inf" => return Some(f64::NEG_INFINITY),
        ".nan" => return Some(f64::NAN),
        _ => {}
    }
    let digits = text.replace('_', "");
    if digits.contains(':') {
        let negative = digits.starts_with('-');
        let rest = digits.strip_prefix(['-', '+']).unwrap_or(&digits);
        let mut value = 0.0_f64;
        for part in rest.split(':') {
            value = value * 60.0 + part.parse::<f64>().ok()?;
        }
        return Some(if negative { -value } else { value });
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{Style, scalar};
    use crate::value::Value;

    fn plain(text: &str) -> Value {
        scalar(text, Style::Plain, None)
    }

    #[test]
    fn plain_scalars_are_typed_as_swift_types_them() {
        assert_eq!(plain("1"), Value::Integer(1));
        assert_eq!(plain("0.5"), Value::Real(0.5));
        assert_eq!(plain("true"), Value::Boolean(true));
        assert_eq!(plain("False"), Value::Boolean(false));
        assert_eq!(plain("yes"), Value::from("yes"));
        assert_eq!(plain("null"), Value::Null);
        assert_eq!(plain("~"), Value::Null);
        assert_eq!(plain(""), Value::Null);
        assert_eq!(plain("2026-11-09"), Value::from("2026-11-09"));
        assert_eq!(plain("0x1F"), Value::Integer(31));
        assert_eq!(plain("017"), Value::Integer(15));
        assert_eq!(plain("0o17"), Value::Integer(15));
        assert_eq!(plain("1_000"), Value::Integer(1000));
        assert_eq!(plain("1:30"), Value::Integer(90));
        assert_eq!(plain("-0"), Value::from("-0"));
        assert_eq!(plain("1e3"), Value::Real(1000.0));
        assert_eq!(
            plain("99999999999999999999"),
            Value::from("99999999999999999999")
        );
        assert_eq!(
            plain("1:59:59:59:59:59:59:59:59:59:59:59:59"),
            Value::from("1:59:59:59:59:59:59:59:59:59:59:59:59")
        );
        assert_eq!(scalar("1", Style::Other, None), Value::from("1"));
        assert_eq!(
            scalar("1", Style::Plain, Some(Some("str"))),
            Value::from("1")
        );
        assert_eq!(scalar("x", Style::Plain, Some(None)), Value::from("x"));
    }
}
