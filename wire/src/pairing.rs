// Copyright (c) 2026 the Sarita project authors

//! Where the field is that ties an answer to its request (`pair by`).

use crate::limits;
use crate::model::{Body, Exchange, Field, Member, Protocol, Type};

/// The pairing field of a request or an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing<'a> {
    /// The names that lead to it, from the message's own fields inwards.
    pub path: Vec<&'a str>,
    /// The field.
    pub field: &'a Field,
}

impl Protocol {
    /// The pairing field in the type `ty`; `None` when the protocol pairs by none, or `ty` does not have it.
    pub fn pairing(&self, ty: &str) -> Option<Pairing<'_>> {
        let Exchange::RequestResponse {
            pair_by: Some(name),
            ..
        } = &self.exchange
        else {
            return None;
        };
        let index = self.types.iter().position(|t| t.name == ty)?;
        let mut path = Vec::new();
        let field = self.pairing_in(index, name, &mut path)?;
        Some(Pairing { path, field })
    }

    /// The field `name` in the type at `index`, or in a struct it always holds; `path` leads to it when it is found.
    fn pairing_in<'a>(
        &'a self,
        index: usize,
        name: &str,
        path: &mut Vec<&'a str>,
    ) -> Option<&'a Field> {
        let Body::Struct { members, .. } = &self.types.get(index)?.body else {
            return None;
        };
        if path.len() > limits::STRUCT_NESTING {
            return None;
        }
        for member in members {
            let Member::Field(field) = member else {
                continue;
            };
            let Some(own) = field.name.as_deref() else {
                continue;
            };
            path.push(own);
            if own == name && field.pairs {
                return Some(field);
            }
            if let Type::Named { index, .. } = field.ty
                && let Some(found) = self.pairing_in(index, name, path)
            {
                return Some(found);
            }
            path.pop();
        }
        None
    }
}
