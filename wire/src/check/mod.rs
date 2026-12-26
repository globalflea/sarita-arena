// Copyright (c) 2026 the Sarita project authors

//! The rules about sizes: recursion that ends, extents that can be found, whole bytes, and what the protocol block
//! asks of its messages.

mod extents;
mod frames;
mod recursion;
mod shape;
mod shapes;
mod wholes;

use crate::error::Issues;
use crate::model::{BitOrder, Body, Endian, Field, Member, Protocol, Type};
use crate::resolve::Resolved;

/// Checks what depends on sizes, and fills in the fixed ones.
pub(crate) fn check(resolved: Resolved, issues: &mut Issues) -> Protocol {
    let mut resolved = resolved;
    recursion::check(&resolved.protocol, &mut resolved.unsound, issues);
    let shapes = shapes::Shapes::of(&resolved.protocol, &resolved.unsound);
    extents::check(&shapes, issues);
    wholes::check(&shapes, issues);
    if resolved.block_whole {
        byte_order(&resolved.protocol, issues);
    }
    frames::check(&resolved, &shapes, issues);
    let sizes: Vec<Option<u64>> = shapes.fixed_sizes();
    for (declared, size) in resolved.protocol.types.iter_mut().zip(sizes) {
        declared.size_bits = size;
    }
    resolved.protocol
}

/// The fields of a type, those in presence maps and chain parts included.
pub(super) fn fields(body: &Body) -> Vec<&Field> {
    match body {
        Body::Chain { parts } => parts.iter().flat_map(|p| &p.fields).collect(),
        Body::Struct { members, .. } => {
            let mut all = Vec::new();
            for member in members {
                match member {
                    Member::Field(field) => all.push(field),
                    Member::Presence(p) => all.extend(p.slots.iter().map(|s| &s.field)),
                }
            }
            all
        }
    }
}

/// An integer that spans bytes without filling them has a meaning only when bytes and bits run the same way:
/// big-endian with the most significant bit first, or little-endian with the least significant bit first.
fn byte_order(protocol: &Protocol, issues: &mut Issues) {
    if (protocol.endian == Endian::Big) == (protocol.bits == BitOrder::MsbFirst) {
        return;
    }
    let uneven = |ty: &Type| matches!(ty, Type::Unsigned(b) | Type::Signed(b) if *b > 8 && !b.is_multiple_of(8));
    for field in protocol.types.iter().flat_map(|t| fields(&t.body)) {
        let mut ty = &field.ty;
        while let Type::Array { element, .. } = ty {
            ty = element;
        }
        let found = match ty {
            Type::Match { arms, .. } => arms.iter().any(|arm| uneven(&arm.ty)),
            other => uneven(other),
        };
        if found {
            issues.add_expecting(
                field.at,
                "an integer over 8 bits that is not whole bytes has no order here",
                "`endian: big` with `bits: msb_first`, or `endian: little` with `bits: lsb_first`",
            );
        }
    }
}
