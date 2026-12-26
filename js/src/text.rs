// Copyright (c) 2026 the Sarita project authors

//! Text that goes into generated JavaScript.

use std::fmt::Write as _;

/// A JavaScript string literal for `text`: quotes, backslashes, control characters and the line separators
/// U+2028/U+2029 escaped, so any text (an error message, a path) stays one valid literal.
pub fn js_string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' | '\u{2029}' | '\u{0}'..='\u{1F}' | '\u{7F}' => {
                // Writing to a String cannot fail.
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::js_string_literal;

    #[test]
    fn a_literal_escapes_quotes_backslashes_controls_and_line_separators() {
        assert_eq!(
            js_string_literal("a\nb\u{2028}\"\\\u{1}"),
            "\"a\\nb\\u2028\\\"\\\\\\u0001\""
        );
    }
}
