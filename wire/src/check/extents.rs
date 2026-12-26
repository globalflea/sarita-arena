// Copyright (c) 2026 the Sarita project authors

//! Where everything ends: only fields of fixed sizes come after what runs to the end of its region, and what repeats or is
//! optional has an end of its own.

use super::shape::Size;
use super::shapes::{Measures, Shapes};
use crate::error::{Issues, Place};
use crate::limits;
use crate::model::{Body, Derived, Field, Member, Part, Presence, Type};

pub(super) fn check(shapes: &Shapes<'_>, issues: &mut Issues) {
    for (index, declared) in shapes.protocol.types.iter().enumerate() {
        let shape = shapes.named(index);
        if matches!(shape.size, Size::Fixed(bits) if bits > limits::FIXED_BITS) {
            issues.add(
                declared.at,
                format!(
                    "`{}` is larger than {} bits",
                    declared.name,
                    limits::FIXED_BITS
                ),
            );
        }
        match &declared.body {
            Body::Struct { members, .. } => struct_members(shapes, members, issues),
            // With a mistake in a field, its parts are not what was written.
            Body::Chain { .. } if shape.unsound => {}
            Body::Chain { parts } => parts.iter().for_each(|p| part(shapes, p, issues)),
        }
    }
}

fn struct_members(shapes: &Shapes<'_>, members: &[Member], issues: &mut Issues) {
    let measures = Measures::of(members);
    for (index, member) in members.iter().enumerate() {
        let shape = shapes.member(member, index, &measures);
        if shape.open && !shape.unsound {
            // What a length over several fields bounds ends with the last of them.
            let around = measures.ranges.iter();
            let around = around.filter(|(first, last)| (*first..=*last).contains(&index));
            // Of several lengths, the one that ends first.
            let last = around.map(|(_, last)| *last).min();
            let last = last.unwrap_or(members.len());
            let after = members.iter().enumerate().skip(index.saturating_add(1));
            let mut after = after.take_while(|(at, _)| *at <= last);
            if let Some((_, next)) = after.find(|(at, m)| !trails(shapes, m, *at, &measures)) {
                runs_on(named(member), position(next), issues);
            }
        }
        match member {
            Member::Field(field) => {
                let counted = measures.counted.contains(&index);
                inside(shapes, &field.ty, field.at, counted, issues);
            }
            Member::Presence(presence) => slots(shapes, presence, issues),
        }
    }
}

/// Whether a member may follow what runs to the end of its region: its size is known before any byte is read, and it
/// does not itself say where that region ends.
fn trails(shapes: &Shapes<'_>, member: &Member, index: usize, measures: &Measures) -> bool {
    let shape = shapes.member(member, index, measures);
    let ends = matches!(
        member,
        Member::Field(Field {
            derived: Some(Derived::Length { .. }),
            ..
        })
    );
    shape.unsound || (matches!(shape.size, Size::Fixed(_)) && !shape.rest && !ends)
}

fn runs_on(what: &str, next: Place, issues: &mut Issues) {
    issues.add_expecting(
        next,
        format!("this comes after {what}, which runs to the end of its region"),
        "a `@length_of` or `@count_of` that bounds what is before it, or only fields of fixed sizes here",
    );
}

fn named(member: &Member) -> &str {
    match member {
        Member::Field(Field {
            name: Some(name), ..
        }) => name,
        Member::Field(_) => "a spare",
        Member::Presence(_) => "a presence map",
    }
}

fn position(member: &Member) -> Place {
    match member {
        Member::Field(field) => field.at,
        Member::Presence(presence) => presence.at,
    }
}

fn slots(shapes: &Shapes<'_>, presence: &Presence, issues: &mut Issues) {
    for (index, slot) in presence.slots.iter().enumerate() {
        let shape = shapes.ty(&slot.field.ty);
        let next = presence.slots.get(index.saturating_add(1));
        if shape.open
            && !shape.unsound
            && let Some(next) = next
        {
            let what = slot.field.name.as_deref().unwrap_or("a spare");
            runs_on(what, next.field.at, issues);
        }
        if shape.rest && !shape.unsound {
            rest(slot.field.at, "an optional field", issues);
        }
        inside(shapes, &slot.field.ty, slot.field.at, false, issues);
    }
}

/// `@length_of(rest)` gives the end of the message, so it is read exactly once in each.
fn rest(place: Place, site: &str, issues: &mut Issues) {
    issues.add_expecting(
        place,
        format!("{site} holds a `@length_of(rest)`"),
        "`rest` only where every message has it: directly in the message or in a struct it always holds",
    );
}

/// Arrays and choices inside a field's type.
fn inside(shapes: &Shapes<'_>, ty: &Type, at: Place, counted: bool, issues: &mut Issues) {
    match ty {
        Type::Array { element, count } => {
            let shape = shapes.ty(element);
            if shape.unsound {
                return;
            }
            if shape.open {
                issues.add_expecting(
                    at,
                    "the elements of this array have no end of their own",
                    "elements of a fixed size, or with a count or length inside",
                );
            } else if shape.empty && count.is_none() && !counted {
                issues.add(
                    at,
                    "the elements of this array can be empty, so nothing says how many there are",
                );
            }
            if shape.rest {
                rest(at, "an array element", issues);
            }
            inside(shapes, element, at, false, issues);
        }
        Type::Match { arms, .. } => {
            for arm in arms {
                let shape = shapes.ty(&arm.ty);
                if shape.rest && !shape.unsound {
                    rest(arm.at, "an arm of a `match`", issues);
                }
                inside(shapes, &arm.ty, arm.at, false, issues);
            }
        }
        _ => {}
    }
}

/// A part of a chain: fields of fixed sizes, together a whole number of bytes less one bit.
fn part(shapes: &Shapes<'_>, part: &Part, issues: &mut Issues) {
    let mut bits = Some(0u64);
    for field in &part.fields {
        let shape = shapes.ty(&field.ty);
        match shape.size {
            Size::Fixed(size) if !shape.unsound => {
                bits = bits.map(|b| b.saturating_add(size));
            }
            _ => {
                bits = None;
                if !shape.unsound {
                    issues.add_expecting(
                        field.at,
                        "a field of a chain has no fixed size",
                        "a type whose values all have the same size",
                    );
                }
            }
        }
    }
    if let Some(bits) = bits.filter(|bits| bits % 8 != 7) {
        issues.add_expecting(
            part.at,
            format!("this part has {bits} bits"),
            "a whole number of bytes less one bit (7, 15, 23, …): the last bit says whether another part follows",
        );
    }
}
