// Copyright (c) 2026 the Sarita project authors

//! Small helpers of the parser: groups, operators, numbers and durations as written.

use super::ast::{CompareOp, Expr};

/// One child as it is, more as a group made by `make`.
pub(crate) fn group(mut children: Vec<Expr>, make: fn(Vec<Expr>) -> Expr) -> Expr {
    if children.len() == 1
        && let Some(only) = children.pop()
    {
        return only;
    }
    make(children)
}

/// The comparison written `op` (`=`, `!=`, `<`, `<=`, `>`, `>=`).
pub(crate) fn compare_op(op: &str) -> CompareOp {
    match op {
        "!=" => CompareOp::Ne,
        "<" => CompareOp::Lt,
        "<=" => CompareOp::Le,
        ">" => CompareOp::Gt,
        ">=" => CompareOp::Ge,
        _ => CompareOp::Eq,
    }
}

/// `-?digits(.digits)?`.
pub(crate) fn is_number(word: &str) -> bool {
    let digits = word.strip_prefix('-').unwrap_or(word);
    let (whole, fraction) = digits
        .split_once('.')
        .map_or((digits, None), |(w, f)| (w, Some(f)));
    let all_digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    all_digits(whole) && fraction.is_none_or(all_digits)
}

/// A duration (`250us`, `500ms`, `1.5s`, `2m`, `1h`) in microseconds.
pub(crate) fn duration_micros(word: &str) -> Option<f64> {
    let units: [(&str, f64); 5] = [
        ("us", 1.0),
        ("ms", 1e3),
        ("s", 1e6),
        ("m", 6e7),
        ("h", 3.6e9),
    ];
    units.iter().find_map(|(unit, scale)| {
        let number = word.strip_suffix(unit)?;
        (is_number(number) && !number.starts_with('-'))
            .then(|| number.parse::<f64>().ok())
            .flatten()
            .map(|n| n * scale)
    })
}
