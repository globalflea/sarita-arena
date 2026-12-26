// Copyright (c) 2026 the Sarita project authors

//! The names an expression reads.

use crate::lang::ast::{Expr, VarPath};

/// Every path the expression reads, in the order written (left to right, depth first).
pub fn variables(expr: &Expr) -> Vec<&VarPath> {
    let mut found = Vec::new();
    collect(expr, &mut found);
    found
}

fn collect<'e>(expr: &'e Expr, found: &mut Vec<&'e VarPath>) {
    match expr {
        Expr::Variable(path) | Expr::TypeCheck { path, .. } => found.push(path),
        Expr::Binary { left, right, .. } => {
            collect(left, found);
            collect(right, found);
        }
        Expr::Unary { operand, .. } => collect(operand, found),
        Expr::Object(fields) => fields.values().for_each(|value| collect(value, found)),
        Expr::Array(items)
        | Expr::Call {
            arguments: items, ..
        } => items.iter().for_each(|item| collect(item, found)),
        Expr::Literal(_) | Expr::Duration(_) => {}
    }
}
