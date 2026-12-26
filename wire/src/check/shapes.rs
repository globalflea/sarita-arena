// Copyright (c) 2026 the Sarita project authors

//! The shapes of a protocol's types, worked out together.

use std::collections::HashSet;

use super::shape::{NOTHING, PENDING, Shape, Size};
use crate::model::{
    Body, Derived, Field, Member, Presence, Protocol, Region, TextEncoding, Type, TypeDeclaration,
};

/// The shapes of a protocol's types.
pub(super) struct Shapes<'a> {
    pub(super) protocol: &'a Protocol,
    shapes: Vec<Shape>,
}

impl<'a> Shapes<'a> {
    pub(super) fn of(protocol: &'a Protocol, unsound: &HashSet<usize>) -> Shapes<'a> {
        let shapes = (0..protocol.types.len()).map(|index| Shape {
            unsound: unsound.contains(&index),
            ..PENDING
        });
        let mut all = Shapes {
            protocol,
            shapes: shapes.collect(),
        };
        // A type may contain itself, so this goes on until nothing changes; a shape only ever gets wider.
        let indices = 0..protocol.types.len();
        loop {
            let mut changed = false;
            for index in indices.clone().chain(indices.clone().rev()) {
                let Some(declared) = protocol.types.get(index) else {
                    continue;
                };
                let old = all.named(index);
                let new = old.or(all.declared(declared));
                if new != old {
                    changed = true;
                    if let Some(entry) = all.shapes.get_mut(index) {
                        *entry = new;
                    }
                }
            }
            if !changed {
                return all;
            }
        }
    }

    pub(super) fn named(&self, index: usize) -> Shape {
        self.shapes.get(index).copied().unwrap_or(PENDING)
    }

    pub(super) fn fixed_sizes(&self) -> Vec<Option<u64>> {
        let size = |shape: &Shape| match shape.size {
            Size::Fixed(bits) => Some(bits),
            _ => None,
        };
        self.shapes.iter().map(size).collect()
    }

    /// The whole of one type.
    fn declared(&self, declared: &TypeDeclaration) -> Shape {
        match &declared.body {
            // A part that is not whole bytes with its continuation bit is reported on its own.
            Body::Chain { parts } => {
                let part = |fields: &[Field]| {
                    let all = fields.iter().map(|f| self.ty(&f.ty));
                    all.fold(Shape::fixed(1), Shape::then)
                };
                let first = parts.first().map_or(NOTHING, |p| part(&p.fields));
                let later = parts.iter().skip(1).map(|p| part(&p.fields));
                let longest = later.fold((first, first), |(any, so_far), next| {
                    let so_far = so_far.then(next);
                    (any.or(so_far), so_far)
                });
                Shape {
                    remainders: longest.0.remainders.min(1),
                    ..longest.0
                }
            }
            Body::Struct { members, .. } => {
                let all = self.run(members, 0, members.len());
                let measures_itself = members.iter().any(|m| {
                    matches!(
                        m,
                        Member::Field(Field {
                            derived: Some(Derived::Length { of: Region::Whole }),
                            ..
                        })
                    )
                });
                if measures_itself { all.measured() } else { all }
            }
        }
    }

    /// The members from `from` up to `to` (not included), one after the other.
    pub(super) fn run(&self, members: &[Member], from: usize, to: usize) -> Shape {
        let measures = Measures::of(members);
        let mut shapes = vec![NOTHING];
        for (index, member) in members.iter().enumerate().take(to).skip(from) {
            let before = shapes.last().copied().unwrap_or(NOTHING);
            let own = self.member(member, index, &measures);
            let mut after = before.then(own);
            // What a length over several fields measures is whole bytes; of several that end here, the longest says so.
            let ending = measures.ranges.iter().filter(|(_, last)| *last == index);
            let start = ending.filter_map(|(first, _)| first.checked_sub(from));
            if let Some(ahead) = start.min().and_then(|steps| shapes.get(steps)) {
                after.remainders = ahead.remainders;
            }
            shapes.push(after);
        }
        // It is open when a field is that no length ends: the lengths may lie across each other.
        let mut run = members.iter().enumerate().take(to).skip(from);
        let ended = |index: usize| {
            let mut ranges = measures.ranges.iter();
            ranges.any(|(first, last)| (*first..=*last).contains(&index) && *last < to)
        };
        Shape {
            open: run.any(|(i, m)| self.member(m, i, &measures).open && !ended(i)),
            ..shapes.last().copied().unwrap_or(NOTHING)
        }
    }

    /// One member, bounded by the count or length that measures it.
    pub(super) fn member(&self, member: &Member, index: usize, measures: &Measures) -> Shape {
        match member {
            Member::Presence(presence) => self.presence(presence),
            Member::Field(field) => {
                let mut shape = self.ty(&field.ty);
                if measures.sized.contains(&index) {
                    shape = shape.measured();
                } else if measures.counted.contains(&index)
                    && let Type::Array { element, .. } = &field.ty
                {
                    shape.open = self.ty(element).open;
                }
                shape.rest |= matches!(field.derived, Some(Derived::Length { of: Region::Rest }));
                shape
            }
        }
    }

    fn presence(&self, presence: &Presence) -> Shape {
        let bitmap = if presence.extended {
            Shape {
                size: Size::Varies,
                ..Shape::fixed(8)
            }
        } else {
            Shape::fixed(u64::from(presence.bits))
        };
        presence.slots.iter().fold(bitmap, |all, slot| {
            all.then(NOTHING.or(self.ty(&slot.field.ty)))
        })
    }

    pub(super) fn ty(&self, ty: &Type) -> Shape {
        match ty {
            Type::Unsigned(bits) | Type::Signed(bits) | Type::Float(bits) => {
                Shape::fixed(u64::from(*bits))
            }
            Type::Bool => Shape::fixed(1),
            Type::Bytes(Some(length)) => Shape::fixed(length.saturating_mul(8)),
            Type::Bytes(None) => Shape {
                size: Size::Varies,
                open: true,
                ..NOTHING
            },
            Type::Text { length, encoding } => {
                let bits = match encoding {
                    TextEncoding::Declared { index, .. } => {
                        self.protocol.encodings.get(*index).map_or(8, |e| e.bits)
                    }
                    _ => 8,
                };
                Shape::fixed(length.saturating_mul(u64::from(bits)))
            }
            Type::Array {
                element,
                count: Some(count),
            } => self.ty(element).times(*count),
            Type::Array {
                element,
                count: None,
            } => Shape {
                open: true,
                ..self.ty(element).repeated()
            },
            Type::Named { index, .. } => self.named(*index),
            Type::Match { arms, .. } => {
                let arms = arms.iter().map(|arm| self.ty(&arm.ty));
                arms.reduce(Shape::or).unwrap_or(NOTHING)
            }
        }
    }
}

/// Which members of a struct are measured by a count or a length.
#[derive(Default)]
pub(super) struct Measures {
    pub(super) counted: HashSet<usize>,
    pub(super) sized: HashSet<usize>,
    /// The first and the last member of each length over several fields. They may share members.
    pub(super) ranges: Vec<(usize, usize)>,
}

impl Measures {
    pub(super) fn of(members: &[Member]) -> Measures {
        let mut measures = Measures::default();
        for member in members {
            let Member::Field(field) = member else {
                continue;
            };
            match &field.derived {
                Some(Derived::Count { of }) => {
                    measures.counted.insert(of.member);
                }
                Some(Derived::Length {
                    of: Region::Fields { from, to },
                }) => {
                    if from.member == to.member {
                        measures.sized.insert(to.member);
                    } else {
                        measures.ranges.push((from.member, to.member));
                    }
                }
                _ => {}
            }
        }
        measures
    }
}
