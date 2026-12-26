// Copyright (c) 2026 the Sarita project authors

//! JSON text as Foundation writes it with `.prettyPrinted` and `.sortedKeys` (Swift's `--report json`, its
//! `--coverage` file and its counterexample files): two-space indentation, `"key" : value`, keys in byte order,
//! `/` escaped as `\/`, an empty array or object written over two lines, reals as `Double.description` without a
//! trailing `.0`.

use serde_json::{Number, Value as Json};

use crate::value::real_text;

/// Nesting deeper than this is written as `null` (the documents written here are a few levels deep).
const MAX_DEPTH: usize = 64;

/// `value` as Foundation's pretty, sorted-key JSON (no trailing newline).
pub fn pretty(value: &Json) -> String {
    let mut out = String::new();
    write_value(&mut out, value, 0, true);
    out
}

/// As `JSONSerialization` writes with `.prettyPrinted`, `.sortedKeys` and `.withoutEscapingSlashes` (`contract
/// draft --json`): `/` left as it is, and keys in Foundation's numeric, case-insensitive order (`"4XX"` before
/// `"200"`, `"item2"` before `"item10"`).
pub fn pretty_serialization(value: &Json) -> String {
    let mut out = String::new();
    write_value(&mut out, value, 0, false);
    out
}

/// Foundation's `compare(_:options: [.numeric, .caseInsensitive, .forcedOrdering])` for keys: runs of digits
/// compare by value, other characters by their lower-case form; ties are broken by the plain text.
pub fn numeric_order(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(c);
                        it.next();
                    }
                    digits.trim_start_matches('0').to_owned()
                };
                let (m, n) = (take(&mut x), take(&mut y));
                let order = m.len().cmp(&n.len()).then_with(|| m.cmp(&n));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(c), Some(d)) => {
                let order = c.to_lowercase().cmp(d.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// A JSON string literal as Foundation writes it: `"`, `\` and `/` escaped, the short escapes for control
/// characters that have one and `\u00xx` for the others; everything else verbatim (UTF-8).
pub fn string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    push_string(&mut out, text, true);
    out
}

/// A real as Swift's encoders write it: `Double.description` (`0.01`, `1e-05`), whole numbers without `.0`.
/// Non-finite values (which JSON cannot hold) are written as `null`.
pub fn real_literal(value: f64) -> String {
    if !value.is_finite() {
        return "null".to_owned();
    }
    let text = real_text(value);
    match text.strip_suffix(".0") {
        Some(whole) => whole.to_owned(),
        None => text,
    }
}

/// `slashes`: `JSONEncoder`'s style (`/` escaped, keys in byte order); otherwise `JSONSerialization`'s (`/` as it
/// is, keys in [`numeric_order`]).
fn write_value(out: &mut String, value: &Json, level: usize, slashes: bool) {
    if level > MAX_DEPTH {
        out.push_str("null");
        return;
    }
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Json::Number(number) => out.push_str(&number_text(number)),
        Json::String(text) => push_string(out, text, slashes),
        Json::Array(items) => {
            let items: Vec<(Option<&str>, &Json)> = items.iter().map(|item| (None, item)).collect();
            write_container(out, ('[', ']'), &items, level, slashes);
        }
        Json::Object(map) => {
            let mut entries: Vec<(Option<&str>, &Json)> = map
                .iter()
                .map(|(key, item)| (Some(key.as_str()), item))
                .collect();
            if slashes {
                entries.sort_by(|a, b| a.0.cmp(&b.0));
            } else {
                entries.sort_by(|a, b| numeric_order(a.0.unwrap_or(""), b.0.unwrap_or("")));
            }
            write_container(out, ('{', '}'), &entries, level, slashes);
        }
    }
}

fn write_container(
    out: &mut String,
    (open, close): (char, char),
    entries: &[(Option<&str>, &Json)],
    level: usize,
    slashes: bool,
) {
    out.push(open);
    out.push('\n');
    if entries.is_empty() {
        out.push('\n');
        indent(out, level);
        out.push(close);
        return;
    }
    let inner = level.saturating_add(1);
    for (i, (key, item)) in entries.iter().enumerate() {
        if i > 0 {
            out.push_str(",\n");
        }
        indent(out, inner);
        if let Some(key) = key {
            push_string(out, key, slashes);
            out.push_str(" : ");
        }
        write_value(out, item, inner, slashes);
    }
    out.push('\n');
    indent(out, level);
    out.push(close);
}

fn indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

fn number_text(number: &Number) -> String {
    if let Some(n) = number.as_u64() {
        n.to_string()
    } else if let Some(n) = number.as_i64() {
        n.to_string()
    } else {
        number
            .as_f64()
            .map_or_else(|| "null".to_owned(), real_literal)
    }
}

fn push_string(out: &mut String, text: &str, slashes: bool) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if slashes => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}
