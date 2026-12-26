// Copyright (c) 2026 the Sarita project authors

//! What the protocol block asks of the types it names: whole bytes, an end that can be found, the pairing field.

use std::collections::{HashMap, HashSet};

use super::fields;
use super::shape::Size;
use super::shapes::Shapes;
use crate::error::Issues;
use crate::limits;
use crate::model::{Body, Derived, Exchange, Field, Member, Region, Transport, Type};
use crate::resolve::{Frame, Resolved};

pub(super) fn check(resolved: &Resolved, shapes: &Shapes<'_>, issues: &mut Issues) {
    let protocol = &resolved.protocol;
    for frame in &resolved.frames {
        let Some(declared) = protocol.types.get(frame.index) else {
            continue;
        };
        let Body::Struct { message, .. } = &declared.body else {
            issues.add_expecting(
                frame.place,
                format!("`{}` is a chain", frame.name),
                "a declared `message` or `struct`",
            );
            continue;
        };
        let shape = shapes.named(frame.index);
        if shape.unsound {
            continue;
        }
        // A `message` that is not whole has been reported where it is declared.
        if !message && !shape.whole() {
            issues.add_expecting(
                frame.place,
                format!("`{}` is not always a whole number of bytes", frame.name),
                "fields (or spares, `_: uN`) that add up to whole bytes",
            );
        }
        if shape.size == Size::Fixed(0) {
            issues.add(frame.place, format!("`{}` has no bytes", frame.name));
        } else if protocol.transport == Transport::Tcp {
            if extent(shapes, frame.index, 0) == Extent::Unknown {
                issues.add_expecting(
                    frame.place,
                    format!(
                        "the end of a `{}` cannot be found from a fixed-size prefix, as `transport: tcp` needs",
                        frame.name
                    ),
                    "a fixed size, or a length (`@length_of`) before the first field whose size varies",
                );
            }
        } else if matches!(protocol.exchange, Exchange::Message { repeated: true, .. })
            && ((shape.open && !shape.rest) || shape.empty)
        {
            issues.add_expecting(
                frame.place,
                format!(
                    "a datagram of several `{}` cannot be taken apart: nothing says where one ends",
                    frame.name
                ),
                "a fixed size, or a `@length_of(self)` or `@length_of(rest)` in it",
            );
        }
    }
    pairing(resolved, shapes, issues);
}

/// What is known of a type's end once its fixed-size prefix has been read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Extent {
    Unknown,
    Known,
    /// The end of the whole message is known (`@length_of(rest)`).
    Message,
}

fn extent(shapes: &Shapes<'_>, index: usize, depth: usize) -> Extent {
    let shape = shapes.named(index);
    if matches!(shape.size, Size::Fixed(_)) && !shape.rest {
        return Extent::Known;
    }
    let declared = shapes.protocol.types.get(index);
    let Some(Body::Struct { members, .. }) = declared.map(|d| &d.body) else {
        return Extent::Unknown;
    };
    if depth > limits::STRUCT_NESTING {
        return Extent::Unknown;
    }
    // Members measured by a field of the prefix; the prefix ends at the first member whose size varies.
    let mut measured: HashSet<usize> = HashSet::new();
    let mut in_prefix = true;
    for (position, member) in members.iter().enumerate() {
        let (size, holds_rest, nested) = match member {
            Member::Presence(_) => (Size::Varies, false, None),
            Member::Field(field) => {
                match &field.derived {
                    Some(Derived::Length { of: Region::Whole }) if in_prefix => {
                        return Extent::Known;
                    }
                    Some(Derived::Length { of: Region::Rest }) if in_prefix => {
                        return Extent::Message;
                    }
                    Some(Derived::Length {
                        of: Region::Fields { from, to },
                    }) if in_prefix => measured.extend(from.member..=to.member),
                    Some(Derived::Count { of })
                        if in_prefix && elements_fixed(shapes, members, of.member) =>
                    {
                        measured.insert(of.member);
                    }
                    _ => {}
                }
                let shape = shapes.ty(&field.ty);
                let nested = match field.ty {
                    Type::Named { index, .. } => Some(index),
                    _ => None,
                };
                (shape.size, shape.rest, nested)
            }
        };
        let varies = !matches!(size, Size::Fixed(_));
        if in_prefix
            && (holds_rest || (varies && !measured.contains(&position)))
            && let Some(nested) = nested
        {
            match extent(shapes, nested, depth.saturating_add(1)) {
                Extent::Message => return Extent::Message,
                Extent::Known => {
                    measured.insert(position);
                }
                Extent::Unknown => {}
            }
        }
        if varies {
            if !measured.contains(&position) {
                return Extent::Unknown;
            }
            in_prefix = false;
        }
    }
    Extent::Known
}

fn elements_fixed(shapes: &Shapes<'_>, members: &[Member], position: usize) -> bool {
    match members.get(position) {
        Some(Member::Field(Field {
            ty: Type::Array { element, .. },
            ..
        })) => matches!(shapes.ty(element).size, Size::Fixed(_)),
        _ => false,
    }
}

/// `pair by name`: in every request and answer exactly one field of that name, always there and marked `@pairs`;
/// `@pairs` on no other field.
fn pairing(resolved: &Resolved, shapes: &Shapes<'_>, issues: &mut Issues) {
    let types = &resolved.protocol.types;
    let wanted = resolved.pairing.as_ref();
    if resolved.block_whole {
        for field in types.iter().flat_map(|t| fields(&t.body)) {
            if field.pairs && field.name.as_ref() != wanted.map(|(name, _)| name) {
                issues.add_expecting(
                    field.at,
                    "`@pairs` on a field the `protocol` block does not pair by",
                    "`pair by` and this field's name in the `protocol` block",
                );
            }
        }
    }
    let Some((name, place)) = wanted else {
        return;
    };
    let mut found: HashMap<usize, Vec<&Field>> = HashMap::new();
    let mut first: Option<(&Frame, &Field)> = None;
    for frame in &resolved.frames {
        if shapes.named(frame.index).unsound {
            continue;
        }
        always(shapes, frame.index, name, 0, &mut found);
        let fields = found.get(&frame.index).cloned().unwrap_or_default();
        match fields.as_slice() {
            [] => issues.add_expecting(
                *place,
                format!("`{}` has no field `{name}`", frame.name),
                "a field that is always there, in the type itself or in a struct it always holds",
            ),
            [field] => {
                if !field.pairs {
                    issues.add_expecting(
                        field.at,
                        format!("`{name}` pairs answers with requests but is not marked"),
                        "`@pairs` on this field",
                    );
                }
                if let Some((other, _)) = first.filter(|(_, f)| f.ty != field.ty) {
                    issues.add(
                        *place,
                        format!(
                            "`{name}` has different types in `{}` and `{}`",
                            other.name, frame.name
                        ),
                    );
                }
                first = first.or(Some((frame, field)));
            }
            _ => issues.add(
                *place,
                format!("`{}` holds more than one field `{name}`", frame.name),
            ),
        }
    }
}

/// Records in `found` the fields called `name` that are always there in a type (two at most).
fn always<'a>(
    shapes: &Shapes<'a>,
    index: usize,
    name: &str,
    depth: usize,
    found: &mut HashMap<usize, Vec<&'a Field>>,
) {
    if depth > limits::STRUCT_NESTING || found.contains_key(&index) {
        return;
    }
    let mut own: Vec<&'a Field> = Vec::new();
    if let Some(Body::Struct { members, .. }) = shapes.protocol.types.get(index).map(|t| &t.body) {
        for member in members {
            let Member::Field(field) = member else {
                continue;
            };
            if field.name.as_deref() == Some(name) {
                own.push(field);
            }
            if let Type::Named { index, .. } = field.ty {
                always(shapes, index, name, depth.saturating_add(1), found);
                own.extend(found.get(&index).into_iter().flatten());
            }
        }
    }
    own.truncate(2);
    found.insert(index, own);
}
