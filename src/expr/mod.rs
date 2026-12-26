// Copyright (c) 2026 the Sarita project authors

//! Evaluating expressions against the values a run can see.
//!
//! Evaluation is total: it never fails and never panics; anything that cannot be computed is `null` (or `false` for
//! comparisons and checks). The rules are those of the user guide, chapter 8:
//!
//! - `+ - *` of two integers give an integer (`null` on overflow); with a real on either side, a real; `+` also
//!   joins two strings. `/` always gives a real (`null` when dividing by zero). `%` takes two integers.
//! - `==` and `!=` compare values and types: `3 == 3.0` is false. `< <= > >=` compare numbers of either kind
//!   (as reals, like Swift); with anything else they are false.
//! - `&&`, `||` and `!` treat only `true` as true.
//! - `contains` and `matches`: see [`contains`]; a pattern that does not compile matches nothing.
//! - A duration is its number of microseconds. A missing name or field is `null`.
//! - The one function is `math.abs` (name case-insensitive). Any other call is `null` here; the analyzer rejects
//!   such calls when the file loads.

mod structure;
mod variables;

use regex::Regex;

pub use structure::{contains, structure_matches};
pub use variables::variables;

use crate::lang::ast::{BinaryOp, Expr, Literal, TypeName, UnaryOp, VarPath};
use crate::value::{Object, PathSegment, Value, follow};

/// The functions scenario expressions may call, with their number of arguments (names in lower case).
pub const FUNCTIONS: &[(&str, usize)] = &[("math.abs", 1)];

/// Compiles a `matches` pattern; the error text says why it is invalid.
pub fn compile_pattern(pattern: &str) -> Result<Regex, String> {
    Regex::new(pattern).map_err(|error| error.to_string())
}

/// The value of `expr`, reading names from `context` (top-level names such as `Shared`, `Arena`, `Event`, `body`).
pub fn evaluate(expr: &Expr, context: &Object) -> Value {
    match expr {
        Expr::Literal(literal) => literal_value(literal),
        Expr::Duration(duration) => {
            Value::Integer(i64::try_from(duration.as_micros()).unwrap_or(i64::MAX))
        }
        Expr::Variable(path) => read(path, context).cloned().unwrap_or_default(),
        Expr::TypeCheck { path, type_name } => {
            Value::Boolean(read(path, context).is_some_and(|v| has_type(v, type_name)))
        }
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
        } => Value::Boolean(!evaluate(operand, context).is_true()),
        Expr::Unary {
            op: UnaryOp::Negate,
            operand,
        } => negate(evaluate(operand, context)),
        Expr::Binary { op, left, right } => {
            binary(*op, evaluate(left, context), evaluate(right, context))
        }
        Expr::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), evaluate(v, context)))
                .collect(),
        ),
        Expr::Array(items) => {
            Value::Array(items.iter().map(|item| evaluate(item, context)).collect())
        }
        Expr::Call { name, arguments } => {
            let arguments: Vec<Value> = arguments
                .iter()
                .map(|argument| evaluate(argument, context))
                .collect();
            call(name, &arguments)
        }
    }
}

/// Whether `expr` evaluates to exactly `true`.
pub fn holds(expr: &Expr, context: &Object) -> bool {
    evaluate(expr, context).is_true()
}

fn literal_value(literal: &Literal) -> Value {
    match literal {
        Literal::String(text) => Value::String(text.clone()),
        Literal::Integer(i) => Value::Integer(*i),
        Literal::Real(r) => Value::Real(*r),
        Literal::Boolean(b) => Value::Boolean(*b),
    }
}

/// The value at `path`, if there is one. `NAME.message` is `NAME.body` for the names given to [`name_content`].
pub fn read<'v>(path: &VarPath, context: &'v Object) -> Option<&'v Value> {
    let root = context.get(path.root())?;
    if let Some((PathSegment::Key(key), rest)) = path.rest().split_first()
        && key == MESSAGE
        && root.get(MESSAGE).is_none()
        && context.contains_key(&content_mark(path.root()))
    {
        return follow(root.get("body")?, rest);
    }
    follow(root, path.rest())
}

/// The second name for the content of an answer or a delivery, whose first name is `body`.
pub(crate) const MESSAGE: &str = "message";

/// Makes `name.message` in expressions read `name.body`. The value itself stays as it is: a check that compares or
/// prints the whole of it sees `body` only.
pub(crate) fn name_content(context: &mut Object, name: &str) {
    context.insert(content_mark(name), Value::Null);
}

/// Takes back [`name_content`]: `name` now stands for something else.
pub(crate) fn forget_content(context: &mut Object, name: &str) {
    context.remove(&content_mark(name));
}

/// The entry of a context that says so; no expression can read it, because a top-level name has no dot.
fn content_mark(name: &str) -> String {
    format!("{name}.{MESSAGE}")
}

fn has_type(value: &Value, type_name: &TypeName) -> bool {
    matches!(
        (type_name, value),
        (TypeName::String, Value::String(_))
            | (TypeName::Number, Value::Integer(_) | Value::Real(_))
            | (TypeName::Integer, Value::Integer(_))
            | (TypeName::Real, Value::Real(_))
            | (TypeName::Boolean, Value::Boolean(_))
            | (TypeName::Array, Value::Array(_))
            | (TypeName::Object, Value::Object(_))
    )
}

fn negate(value: Value) -> Value {
    match value {
        Value::Integer(i) => i.checked_neg().map_or(Value::Null, Value::Integer),
        Value::Real(r) => Value::Real(-r),
        _ => Value::Null,
    }
}

fn binary(op: BinaryOp, left: Value, right: Value) -> Value {
    let compare = |test: fn(f64, f64) -> bool| match (left.as_f64(), right.as_f64()) {
        (Some(l), Some(r)) => Value::Boolean(test(l, r)),
        _ => Value::Boolean(false),
    };
    match op {
        BinaryOp::And => Value::Boolean(left.is_true() && right.is_true()),
        BinaryOp::Or => Value::Boolean(left.is_true() || right.is_true()),
        BinaryOp::Equal => Value::Boolean(left == right),
        BinaryOp::NotEqual => Value::Boolean(left != right),
        BinaryOp::Less => compare(|l, r| l < r),
        BinaryOp::LessEqual => compare(|l, r| l <= r),
        BinaryOp::Greater => compare(|l, r| l > r),
        BinaryOp::GreaterEqual => compare(|l, r| l >= r),
        BinaryOp::Add | BinaryOp::Subtract | BinaryOp::Multiply => arithmetic(op, &left, &right),
        BinaryOp::Divide => match (left.as_f64(), right.as_f64()) {
            (Some(l), Some(r)) if r != 0.0 => Value::Real(l / r),
            _ => Value::Null,
        },
        BinaryOp::Modulo => match (left, right) {
            (Value::Integer(l), Value::Integer(r)) => {
                l.checked_rem(r).map_or(Value::Null, Value::Integer)
            }
            _ => Value::Null,
        },
        BinaryOp::Matches => match (&left, &right) {
            (Value::String(text), Value::String(pattern)) => {
                Value::Boolean(compile_pattern(pattern).is_ok_and(|regex| regex.is_match(text)))
            }
            _ => Value::Boolean(false),
        },
        BinaryOp::Contains => Value::Boolean(contains(&left, &right)),
    }
}

/// `+ - *`: integer arithmetic for two integers (overflow is `null`), string joining for `+`, otherwise reals.
fn arithmetic(op: BinaryOp, left: &Value, right: &Value) -> Value {
    if let (Value::Integer(l), Value::Integer(r)) = (left, right) {
        let result = match op {
            BinaryOp::Add => l.checked_add(*r),
            BinaryOp::Subtract => l.checked_sub(*r),
            _ => l.checked_mul(*r),
        };
        return result.map_or(Value::Null, Value::Integer);
    }
    if let (BinaryOp::Add, Value::String(l), Value::String(r)) = (op, left, right) {
        return Value::String(format!("{l}{r}"));
    }
    match (left.as_f64(), right.as_f64()) {
        (Some(l), Some(r)) => Value::Real(match op {
            BinaryOp::Add => l + r,
            BinaryOp::Subtract => l - r,
            _ => l * r,
        }),
        _ => Value::Null,
    }
}

/// `math.abs(x)`: an integer stays an integer (except `i64::MIN`, which becomes a real, as in Swift), a real a real.
fn call(name: &str, arguments: &[Value]) -> Value {
    match (name.to_lowercase().as_str(), arguments.first()) {
        ("math.abs", Some(Value::Integer(i))) if *i != i64::MIN => Value::Integer(i.abs()),
        ("math.abs", Some(value)) => value.as_f64().map_or(Value::Null, |r| Value::Real(r.abs())),
        _ => Value::Null,
    }
}
