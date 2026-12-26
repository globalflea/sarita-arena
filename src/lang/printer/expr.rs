// Copyright (c) 2026 the Sarita project authors

//! Expressions, literals and paths as `.arena` text.

use crate::lang::ast::{Expr, Literal, UnaryOp, VarPath};
use crate::lang::token::Keyword;
use crate::value::PathSegment;

/// An expression in canonical form: every binary operation in parentheses, `!` written `not (…)`, object keys
/// quoted and sorted. The text parses back to an equal expression.
pub fn print_expression(expr: &Expr) -> String {
    let mut out = String::new();
    write_expr(expr, &mut out);
    out
}

fn write_expr(expr: &Expr, out: &mut String) {
    match expr {
        Expr::Literal(literal) => out.push_str(&literal_text(literal)),
        Expr::Duration(duration) => out.push_str(&duration.to_string()),
        Expr::Variable(path) => out.push_str(&path_text(path)),
        Expr::TypeCheck { path, type_name } => {
            out.push_str(&path_text(path));
            out.push_str(" is ");
            out.push_str(&type_name.to_string());
        }
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
        } => {
            out.push_str("not (");
            write_expr(operand, out);
            out.push(')');
        }
        Expr::Unary {
            op: UnaryOp::Negate,
            operand,
        } => {
            out.push('-');
            write_expr(operand, out);
        }
        Expr::Binary { op, left, right } => {
            out.push('(');
            write_expr(left, out);
            out.push(' ');
            out.push_str(op.as_str());
            out.push(' ');
            write_expr(right, out);
            out.push(')');
        }
        Expr::Object(fields) => {
            out.push_str("{ ");
            for (i, (key, value)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&quoted(key));
                out.push_str(": ");
                write_expr(value, out);
            }
            out.push_str(" }");
        }
        Expr::Array(items) => {
            out.push('[');
            write_list(items, out);
            out.push(']');
        }
        Expr::Call { name, arguments } => {
            out.push_str(name);
            out.push('(');
            write_list(arguments, out);
            out.push(')');
        }
    }
}

fn write_list(items: &[Expr], out: &mut String) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        write_expr(item, out);
    }
}

/// A literal as source text. Reals are written in plain decimal (the lexer has no exponent form).
pub fn literal_text(literal: &Literal) -> String {
    match literal {
        Literal::String(text) => quoted(text),
        Literal::Integer(i) => i.to_string(),
        Literal::Real(r) => real_literal(*r),
        Literal::Boolean(b) => b.to_string(),
    }
}

/// A real that the lexer reads back as the same number; see `literal_real_text`.
pub(crate) fn real_literal(value: f64) -> String {
    crate::value::literal_real_text(value)
}

/// A path: a key that is a plain name is written `.name`, any other key (a keyword such as `at`, or text that is not
/// a name) `["key"]`, an index `[n]`.
pub fn path_text(path: &VarPath) -> String {
    let mut out = path.root().to_owned();
    for segment in path.rest() {
        match segment {
            PathSegment::Key(key) if is_plain_name(key) => {
                out.push('.');
                out.push_str(key);
            }
            PathSegment::Key(key) => {
                out.push('[');
                out.push_str(&quoted(key));
                out.push(']');
            }
            PathSegment::Index(index) => out.push_str(&format!("[{index}]")),
        }
    }
    out
}

/// Whether `text` lexes as one identifier (not a keyword, `true` or `false`).
pub(crate) fn is_plain_name(text: &str) -> bool {
    let mut chars = text.chars();
    let starts_word = chars
        .next()
        .is_some_and(|c| c == '_' || (c.is_alphabetic() && !c.is_numeric()));
    starts_word
        && chars.all(|c| c.is_alphabetic() || c.is_numeric() || c == '_' || c == '-')
        && Keyword::from_text(text).is_none()
        && text != "true"
        && text != "false"
}

/// A string literal with the escapes the lexer understands (`\"`, `\\`, `\n`, `\t`).
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
