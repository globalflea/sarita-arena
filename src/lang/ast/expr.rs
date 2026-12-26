// Copyright (c) 2026 the Sarita project authors

//! Expressions: conditions, payloads, checks.

use std::collections::BTreeMap;
use std::fmt;

use crate::lang::Duration;
use crate::value::{PathSegment, parse_path};

/// An expression as written in a rule, check, payload or invariant. Evaluate it with [`crate::expr::evaluate`].
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// `left op right`.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// The left operand.
        left: Box<Expr>,
        /// The right operand.
        right: Box<Expr>,
    },
    /// `op operand`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// The operand.
        operand: Box<Expr>,
    },
    /// `path is type`.
    TypeCheck {
        /// The value checked.
        path: VarPath,
        /// The type it must have.
        type_name: TypeName,
    },
    /// A name or path to read (`Arena.Time`, `Shared["Hub"].count`, `body.items[0]`).
    Variable(VarPath),
    /// A string, number or boolean.
    Literal(Literal),
    /// A duration (`250ms`); it evaluates to an integer number of microseconds.
    Duration(Duration),
    /// `{ "key": expr, other: expr }`. When a key is written twice, the last value is kept.
    Object(BTreeMap<String, Expr>),
    /// `[expr, expr]`.
    Array(Vec<Expr>),
    /// `name(arguments)`, where the name may be dotted (`math.abs`).
    Call {
        /// The function name as written.
        name: String,
        /// The arguments.
        arguments: Vec<Expr>,
    },
}

impl Expr {
    /// The literal `true`.
    pub const TRUE: Expr = Expr::Literal(Literal::Boolean(true));

    /// `left op right`.
    pub fn binary(op: BinaryOp, left: Expr, right: Expr) -> Expr {
        Expr::Binary {
            op,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    /// `op operand`.
    pub fn unary(op: UnaryOp, operand: Expr) -> Expr {
        Expr::Unary {
            op,
            operand: Box::new(operand),
        }
    }

    /// Whether the expression reads the current event (`Event` or `Event.…`).
    pub fn references_event(&self) -> bool {
        match self {
            Expr::Variable(path) | Expr::TypeCheck { path, .. } => path.is_event(),
            Expr::Binary { left, right, .. } => left.references_event() || right.references_event(),
            Expr::Unary { operand, .. } => operand.references_event(),
            Expr::Object(fields) => fields.values().any(Expr::references_event),
            Expr::Array(items)
            | Expr::Call {
                arguments: items, ..
            } => items.iter().any(Expr::references_event),
            Expr::Literal(_) | Expr::Duration(_) => false,
        }
    }
}

/// A literal scalar.
#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    /// `"text"`.
    String(String),
    /// `42`.
    Integer(i64),
    /// `3.5`.
    Real(f64),
    /// `true` or `false`.
    Boolean(bool),
}

/// Binary operators, lowest precedence first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOp {
    /// `||`
    Or,
    /// `&&`
    And,
    /// `==` (values and types must match)
    Equal,
    /// `!=`
    NotEqual,
    /// `contains`: substring, element, or partial structure.
    Contains,
    /// `matches`: a regular expression finds a match.
    Matches,
    /// `<`
    Less,
    /// `<=`
    LessEqual,
    /// `>`
    Greater,
    /// `>=`
    GreaterEqual,
    /// `+`
    Add,
    /// `-`
    Subtract,
    /// `*`
    Multiply,
    /// `/` (always a real)
    Divide,
    /// `%` (integers only)
    Modulo,
}

impl BinaryOp {
    /// The operator as written.
    pub const fn as_str(self) -> &'static str {
        match self {
            BinaryOp::Or => "||",
            BinaryOp::And => "&&",
            BinaryOp::Equal => "==",
            BinaryOp::NotEqual => "!=",
            BinaryOp::Contains => "contains",
            BinaryOp::Matches => "matches",
            BinaryOp::Less => "<",
            BinaryOp::LessEqual => "<=",
            BinaryOp::Greater => ">",
            BinaryOp::GreaterEqual => ">=",
            BinaryOp::Add => "+",
            BinaryOp::Subtract => "-",
            BinaryOp::Multiply => "*",
            BinaryOp::Divide => "/",
            BinaryOp::Modulo => "%",
        }
    }

    /// Binding strength: 1 (`||`) to 6 (`*` `/` `%`); higher binds tighter. All are left-associative.
    pub const fn precedence(self) -> u8 {
        match self {
            BinaryOp::Or => 1,
            BinaryOp::And => 2,
            BinaryOp::Equal | BinaryOp::NotEqual | BinaryOp::Contains | BinaryOp::Matches => 3,
            BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual => 4,
            BinaryOp::Add | BinaryOp::Subtract => 5,
            BinaryOp::Multiply | BinaryOp::Divide | BinaryOp::Modulo => 6,
        }
    }
}

/// Prefix operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    /// `!` or `not`: true only for a value that is not exactly `true`.
    Not,
    /// `-`: negation of a number.
    Negate,
}

/// The type named after `is`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeName {
    /// `string`
    String,
    /// `number`: an integer or a real.
    Number,
    /// `integer`
    Integer,
    /// `real`
    Real,
    /// `boolean`
    Boolean,
    /// `array`
    Array,
    /// `object`
    Object,
    /// Any other word. No value has such a type, so the check is always false; the analyzer reports it.
    Unknown(String),
}

impl TypeName {
    /// The type spelled `word`, ignoring case as the Swift version does (`String` is `string`).
    pub fn from_word(word: &str) -> TypeName {
        match word.to_lowercase().as_str() {
            "string" => TypeName::String,
            "number" => TypeName::Number,
            "integer" => TypeName::Integer,
            "real" => TypeName::Real,
            "boolean" => TypeName::Boolean,
            "array" => TypeName::Array,
            "object" => TypeName::Object,
            _ => TypeName::Unknown(word.to_owned()),
        }
    }
}

impl fmt::Display for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TypeName::String => "string",
            TypeName::Number => "number",
            TypeName::Integer => "integer",
            TypeName::Real => "real",
            TypeName::Boolean => "boolean",
            TypeName::Array => "array",
            TypeName::Object => "object",
            TypeName::Unknown(word) => word,
        })
    }
}

/// A path to read: a root name and the keys and indexes after it.
///
/// Paths resolve exactly as in the Swift version: `a.b`, `a["b"]` and `a[0]` are joined into the text `a.b[0]`,
/// which is then split at dots and brackets. So `Shared["Hub"]` and `Shared.Hub` are the same path, and a
/// bracketed key holding a dot reads nested fields (`Shared["a.b"]` reads `Shared.a.b`, as the guide documents).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VarPath {
    root: String,
    rest: Vec<PathSegment>,
}

impl VarPath {
    /// A path from its root name and the segments after it.
    pub fn new(root: impl Into<String>, rest: Vec<PathSegment>) -> VarPath {
        VarPath {
            root: root.into(),
            rest,
        }
    }

    /// Resolves path text (`a.b[0]`) the Swift way; `None` when it can never be read or does not start with a key.
    pub fn from_text(text: &str) -> Option<VarPath> {
        let mut segments = parse_path(text)?.into_iter();
        let Some(PathSegment::Key(root)) = segments.next() else {
            return None;
        };
        Some(VarPath::new(root, segments.collect()))
    }

    /// The root name (`Shared`, `Event`, `Arena`, `body`).
    pub fn root(&self) -> &str {
        &self.root
    }

    /// The keys and indexes after the root.
    pub fn rest(&self) -> &[PathSegment] {
        &self.rest
    }

    /// Whether the path starts with `Event` followed by nothing or a key (the Swift `Event.` prefix test).
    pub fn is_event(&self) -> bool {
        self.root == "Event" && matches!(self.rest.first(), None | Some(PathSegment::Key(_)))
    }
}

impl fmt::Display for VarPath {
    /// The Swift text form, `Shared.Hub.items[0]`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.root)?;
        self.rest
            .iter()
            .try_for_each(|segment| write!(f, "{segment}"))
    }
}
