// Copyright (c) 2026 the Sarita project authors

//! Evaluating an expression against one frame. A payload path is read from the payload parsed as JSON (once per
//! frame, only when a condition needs it); a path that is not there makes its condition false for every operator.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::BTreeMap;

use regex::Regex;
use serde_json::Value as Json;

use super::ast::{CompareOp, Condition, Expr, Field, Literal, RegexLiteral, Segment, Test};
use super::words::{duration_micros, is_number};
use crate::trace::{Frame, class_of};

/// One frame as the evaluator sees it: the frame and, once needed, its payload as JSON.
pub(crate) struct View<'f> {
    frame: &'f Frame,
    json: OnceCell<Option<Json>>,
}

impl<'f> View<'f> {
    pub(crate) fn new(frame: &'f Frame) -> View<'f> {
        View {
            frame,
            json: OnceCell::new(),
        }
    }

    fn json(&self) -> Option<&Json> {
        self.json
            .get_or_init(|| serde_json::from_str(&self.frame.payload).ok())
            .as_ref()
    }
}

/// A field's value: a number, text, or a value inside the payload.
enum Got<'a> {
    Num(f64),
    Text(Cow<'a, str>),
    Json(&'a Json),
}

impl Got<'_> {
    fn number(&self) -> Option<f64> {
        match self {
            Got::Num(n) => Some(*n),
            Got::Json(Json::Number(n)) => n.as_f64(),
            _ => None,
        }
    }

    fn text(&self) -> Cow<'_, str> {
        match self {
            Got::Num(n) => Cow::Owned(n.to_string()),
            Got::Text(t) => Cow::Borrowed(t),
            Got::Json(Json::String(s)) => Cow::Borrowed(s),
            Got::Json(other) => Cow::Owned(other.to_string()),
        }
    }
}

/// Whether `expr` holds for the frame.
pub(crate) fn holds(
    expr: &Expr,
    view: &View<'_>,
    patterns: &BTreeMap<RegexLiteral, Regex>,
) -> bool {
    match expr {
        Expr::And(children) => children.iter().all(|c| holds(c, view, patterns)),
        Expr::Or(children) => children.iter().any(|c| holds(c, view, patterns)),
        Expr::Not(child) => !holds(child, view, patterns),
        Expr::Cond(condition) => condition_holds(condition, view, patterns),
    }
}

fn condition_holds(
    condition: &Condition,
    view: &View<'_>,
    patterns: &BTreeMap<RegexLiteral, Regex>,
) -> bool {
    let values = values(&condition.field, view);
    let time = condition.field == Field::Time;
    values.iter().any(|got| match &condition.test {
        Test::Exists => true,
        Test::Compare(op, literal) => compare(got, *op, literal, time),
        Test::In(literals) => literals
            .iter()
            .any(|l| compare(got, CompareOp::Eq, l, time)),
        Test::Match { negated, regex } => patterns
            .get(regex)
            .is_some_and(|r| r.is_match(&got.text()) != *negated),
    })
}

/// The field's values in the frame (none: the path is not there; more than one: a path through `[*]`).
fn values<'v>(field: &Field, view: &'v View<'_>) -> Vec<Got<'v>> {
    let frame = view.frame;
    let one = match field {
        Field::N => Got::Num(frame.sequence_id as f64),
        Field::Time => Got::Num(frame.timestamp.as_micros() as f64 / 1e6),
        Field::Source => Got::Text(Cow::Borrowed(&frame.source_node)),
        Field::Type => Got::Text(Cow::Borrowed(&frame.event_type)),
        Field::Class => Got::Text(Cow::Borrowed(class_of(&frame.event_type).as_str())),
        Field::Text => Got::Text(Cow::Owned(format!(
            "{} {} {}",
            frame.source_node, frame.event_type, frame.payload
        ))),
        Field::Payload(segments) if segments.is_empty() => Got::Text(Cow::Borrowed(&frame.payload)),
        Field::Payload(segments) => {
            let mut found = Vec::new();
            if let Some(json) = view.json() {
                walk(json, segments, &mut found);
            }
            return found.into_iter().map(Got::Json).collect();
        }
    };
    vec![one]
}

/// Every value at `segments` below `json`.
fn walk<'j>(json: &'j Json, segments: &[Segment], found: &mut Vec<&'j Json>) {
    let Some((first, rest)) = segments.split_first() else {
        found.push(json);
        return;
    };
    match (first, json) {
        (Segment::Name(name), Json::Object(members)) => {
            if let Some(member) = members.get(name) {
                walk(member, rest, found);
            }
        }
        (Segment::Index(index), Json::Array(items)) => {
            if let Some(item) = usize::try_from(*index).ok().and_then(|i| items.get(i)) {
                walk(item, rest, found);
            }
        }
        (Segment::Any, Json::Array(items)) => {
            for item in items {
                walk(item, rest, found);
            }
        }
        _ => {}
    }
}

/// The literal as a number: a number (for `time`: seconds), or for `time` a duration in seconds.
fn literal_number(literal: &Literal, time: bool) -> Option<f64> {
    match literal {
        Literal::Number(text) if is_number(text) => text.parse().ok(),
        Literal::Duration(text) if time => duration_micros(text).map(|us| us / 1e6),
        _ => None,
    }
}

fn compare(got: &Got<'_>, op: CompareOp, literal: &Literal, time: bool) -> bool {
    use std::cmp::Ordering;
    let ordering = match (got.number(), literal_number(literal, time)) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        _ => Some(got.text().as_ref().cmp(literal.text())),
    };
    match op {
        CompareOp::Eq => ordering == Some(Ordering::Equal),
        CompareOp::Ne => ordering.is_some_and(|o| o != Ordering::Equal),
        CompareOp::Lt => ordering == Some(Ordering::Less),
        CompareOp::Le => matches!(ordering, Some(Ordering::Less | Ordering::Equal)),
        CompareOp::Gt => ordering == Some(Ordering::Greater),
        CompareOp::Ge => matches!(ordering, Some(Ordering::Greater | Ordering::Equal)),
        CompareOp::Contains => got.text().contains(literal.text()),
        CompareOp::Like => like(&got.text(), literal.text()),
    }
}

/// Wildcard match of the whole `text`: `*` any run of characters, `?` one character. Linear backtracking over the
/// last `*` only, so the work is at most the product of the two lengths.
pub(crate) fn like(text: &str, pattern: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    let (mut t, mut p) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p = p.saturating_add(1);
            }
            Some(&c) if c == '?' || text.get(t) == Some(&c) => {
                t = t.saturating_add(1);
                p = p.saturating_add(1);
            }
            _ => match star {
                Some((sp, st)) => {
                    p = sp.saturating_add(1);
                    t = st.saturating_add(1);
                    star = Some((sp, t));
                }
                None => return false,
            },
        }
    }
    pattern
        .get(p..)
        .is_some_and(|rest| rest.iter().all(|c| *c == '*'))
}
