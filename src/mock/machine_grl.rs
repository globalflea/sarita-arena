// Copyright (c) 2026 the Sarita project authors

//! GRL text written by the machine compiler: values (JSON as GRL, `"$expr"` as the expression), delays and string
//! literals (Swift `MachineCompiler.value`, `quote`).

use crate::value::{Value, real_text};

pub(crate) fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// A delay: a number, a `$` expression, or the name of a module function to call.
pub(crate) fn delay(v: &Value) -> String {
    match v {
        Value::String(s) if !s.starts_with('$') => format!("{s}()"),
        other => grl_value(other),
    }
}

/// JSON as a GRL value; `"$expr"` is the expression itself.
pub(crate) fn grl_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.strip_prefix('$').map_or_else(|| quote(s), str::to_owned),
        Value::Integer(i) => i.to_string(),
        Value::Real(r) => real_text(*r),
        Value::Boolean(b) => b.to_string(),
        Value::Null => "nil".into(),
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(grl_value).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(fields) => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(k, v)| format!("{}: {}", quote(k), grl_value(v)))
                .collect();
            format!("{{ {} }}", parts.join(", "))
        }
    }
}

/// A GRL string literal: `\\ \" \n \r \t \0` escaped (GRL ends a string at a raw line feed).
pub(crate) fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
