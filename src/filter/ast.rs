// Copyright (c) 2026 the Sarita project authors

//! The syntax tree of a filter expression and its normal form (`Display`): printing a tree and parsing the text
//! gives the same tree. Groups are kept as written (`(a and b) and c` stays two levels), so printing adds
//! parentheses where a group sits inside another group or under `not`, except an `and` inside an `or`.

use std::fmt;

/// A filter expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// All of the children hold (two or more).
    And(Vec<Expr>),
    /// At least one child holds (two or more).
    Or(Vec<Expr>),
    /// The child does not hold.
    Not(Box<Expr>),
    /// One condition on one field.
    Cond(Condition),
}

/// `field op value`, `field in (…)`, `field exists`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    /// The field tested.
    pub field: Field,
    /// What is tested.
    pub test: Test,
}

/// The fields of a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    /// The frame's number in the trace (`sequenceID`, from 1).
    N,
    /// The frame's run time, in seconds.
    Time,
    /// The frame's `sourceNode`.
    Source,
    /// The frame's `eventType`.
    Type,
    /// The class of the frame's type ([`crate::trace::FrameClass`]).
    Class,
    /// The frame as text: source, type and payload, separated by one space.
    Text,
    /// The payload text (no segments), or a value inside the payload read as JSON (`payload.a[0]`).
    Payload(Vec<Segment>),
}

/// One step of a payload path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// An object member: `.name` or `["any name"]`.
    Name(String),
    /// An array element: `[3]`.
    Index(u64),
    /// Every element of an array: `[*]` (a condition holds when it holds for at least one).
    Any,
}

/// What a condition tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Test {
    /// `= != < <= > >= contains like` against one value.
    Compare(CompareOp, Literal),
    /// Equal to one of the values.
    In(Vec<Literal>),
    /// The field (the path) is there.
    Exists,
    /// `=~` (`negated`: `!~`) a regular expression.
    Match {
        /// `!~`.
        negated: bool,
        /// The pattern.
        regex: RegexLiteral,
    },
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    /// `=`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `contains` (substring)
    Contains,
    /// `like` (wildcards `*` and `?`, the whole value)
    Like,
}

impl CompareOp {
    /// The operator as written.
    pub fn as_str(self) -> &'static str {
        match self {
            CompareOp::Eq => "=",
            CompareOp::Ne => "!=",
            CompareOp::Lt => "<",
            CompareOp::Le => "<=",
            CompareOp::Gt => ">",
            CompareOp::Ge => ">=",
            CompareOp::Contains => "contains",
            CompareOp::Like => "like",
        }
    }
}

/// A value written in an expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    /// A quoted string or a bare word.
    Text(String),
    /// A number, as written (`3`, `-1.5`).
    Number(String),
    /// A duration, as written (`500ms`, `2s`, `1m`).
    Duration(String),
    /// `true` or `false`.
    Bool(bool),
    /// `null`.
    Null,
}

impl Literal {
    /// The value as text, for comparisons as text.
    pub fn text(&self) -> &str {
        match self {
            Literal::Text(t) | Literal::Number(t) | Literal::Duration(t) => t,
            Literal::Bool(true) => "true",
            Literal::Bool(false) => "false",
            Literal::Null => "null",
        }
    }
}

/// `/pattern/flags`: the pattern without its escaped slashes (`\/` is `/`), the flags as written.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RegexLiteral {
    /// The pattern given to the regular expression engine.
    pub pattern: String,
    /// The flags (`i`, `m`, `s`, `x`).
    pub flags: String,
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Expr::And(children) => join(f, children, " and ", false),
            Expr::Or(children) => join(f, children, " or ", true),
            Expr::Not(child) => {
                f.write_str("not ")?;
                operand(f, child)
            }
            Expr::Cond(condition) => write!(f, "{condition}"),
        }
    }
}

/// The children of a group; under `or`, an `and` child needs no parentheses (`and` binds tighter).
fn join(f: &mut fmt::Formatter<'_>, children: &[Expr], separator: &str, or: bool) -> fmt::Result {
    for (index, child) in children.iter().enumerate() {
        if index > 0 {
            f.write_str(separator)?;
        }
        match child {
            Expr::And(_) if or => write!(f, "{child}")?,
            _ => operand(f, child)?,
        }
    }
    Ok(())
}

/// A child: groups in parentheses, anything else as it is.
fn operand(f: &mut fmt::Formatter<'_>, child: &Expr) -> fmt::Result {
    match child {
        Expr::And(_) | Expr::Or(_) => write!(f, "({child})"),
        _ => write!(f, "{child}"),
    }
}

impl fmt::Display for Condition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.field)?;
        match &self.test {
            Test::Compare(op, value) => write!(f, " {} {value}", op.as_str()),
            Test::In(values) => {
                f.write_str(" in (")?;
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{value}")?;
                }
                f.write_str(")")
            }
            Test::Exists => f.write_str(" exists"),
            Test::Match { negated, regex } => {
                let op = if *negated { "!~" } else { "=~" };
                write!(
                    f,
                    " {op} /{}/{}",
                    regex.pattern.replace('/', "\\/"),
                    regex.flags
                )
            }
        }
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Field::N => f.write_str("n"),
            Field::Time => f.write_str("time"),
            Field::Source => f.write_str("source"),
            Field::Type => f.write_str("type"),
            Field::Class => f.write_str("class"),
            Field::Text => f.write_str("text"),
            Field::Payload(segments) => {
                f.write_str("payload")?;
                for segment in segments {
                    match segment {
                        Segment::Name(name) if is_plain_name(name) => write!(f, ".{name}")?,
                        Segment::Name(name) => write!(f, "[{}]", quoted(name))?,
                        Segment::Index(index) => write!(f, "[{index}]")?,
                        Segment::Any => f.write_str("[*]")?,
                    }
                }
                Ok(())
            }
        }
    }
}

impl fmt::Display for Literal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Literal::Text(text) => f.write_str(&quoted(text)),
            other => f.write_str(other.text()),
        }
    }
}

/// A member name written after a dot: letters, digits, `_` and `-`.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// `text` as a quoted string with escapes.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
