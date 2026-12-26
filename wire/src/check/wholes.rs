// Copyright (c) 2026 the Sarita project authors

//! Whole bytes: messages, and everything a length or a checksum covers.

use super::shape::{NOTHING, Shape};
use super::shapes::{Measures, Shapes};
use crate::error::Issues;
use crate::model::{Body, Derived, Member, Region};

pub(super) fn check(shapes: &Shapes<'_>, issues: &mut Issues) {
    for (index, declared) in shapes.protocol.types.iter().enumerate() {
        let Body::Struct { message, members } = &declared.body else {
            continue;
        };
        let everything = shapes.run(members, 0, members.len());
        if shapes.named(index).unsound {
            continue;
        }
        if *message && !everything.whole() {
            issues.add_expecting(
                declared.at,
                format!(
                    "the message `{}` is not always a whole number of bytes",
                    declared.name
                ),
                "fields (or spares, `_: uN`) that add up to whole bytes",
            );
        }
        for (own, member) in members.iter().enumerate() {
            let Member::Field(field) = member else {
                continue;
            };
            let (region, what) = match &field.derived {
                Some(Derived::Length { of }) => (of, "what this length measures"),
                Some(Derived::Checksum { of, .. }) => (of, "what this checksum covers"),
                _ => continue,
            };
            let covered = match region {
                Region::Whole => everything,
                Region::Rest => {
                    let before = shapes.run(members, 0, own.saturating_add(1));
                    if !before.whole() {
                        issues.add(
                            field.at,
                            "a `@length_of(rest)` field that does not end at a byte of its struct",
                        );
                    }
                    continue;
                }
                Region::Fields { from, to } => covered(shapes, members, from.member, to.member),
            };
            if !covered.whole() {
                issues.add_expecting(
                    field.at,
                    format!("{what} is not always a whole number of bytes"),
                    "fields that add up to whole bytes",
                );
            }
        }
    }
}

/// The fields from `from` to `to`, before the length that speaks about them bounds them.
fn covered(shapes: &Shapes<'_>, members: &[Member], from: usize, to: usize) -> Shape {
    if from == to
        && let Some(Member::Field(field)) = members.get(from)
    {
        return shapes.ty(&field.ty);
    }
    let measures = Measures::of(members);
    let all = members
        .iter()
        .enumerate()
        .take(to.saturating_add(1))
        .skip(from);
    all.fold(NOTHING, |all, (index, member)| {
        all.then(shapes.member(member, index, &measures))
    })
}
