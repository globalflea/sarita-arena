// Copyright (c) 2026 the Sarita project authors

//! Structs, chains and their fields.

use std::collections::{HashMap, HashSet};

use super::Resolver;
use super::types::integer;
use crate::error::Place;
use crate::model::{Body, Derived, Field, Member, Part, Region, Type, TypeDeclaration};
use crate::syntax::{self, Declaration, Name};

/// The fields of one struct, by name.
#[derive(Default)]
pub(super) struct Scope {
    entries: HashMap<String, Entry>,
    /// Some fields could not be read, so a missing name says nothing.
    broken: bool,
}

#[derive(Clone)]
pub(super) struct Entry {
    /// The index of the member.
    pub(super) member: usize,
    /// In a presence map.
    optional: bool,
    /// Written as `[T]`: its elements can be counted.
    pub(super) array: bool,
    place: Place,
    /// Its type when it can select in a `match`; filled in once the field is resolved.
    pub(super) selector: Option<Type>,
}

/// Where a field stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Site {
    /// The member of a struct with this index.
    Member(usize),
    /// In a presence map.
    Optional,
    /// In a part of a chain.
    Part,
    /// Inside another type (an arm, an element): only types are resolved there.
    Nested,
}

impl Resolver<'_> {
    pub(super) fn type_declaration(&mut self, declaration: &Declaration) -> TypeDeclaration {
        let mut scope = Scope {
            entries: HashMap::new(),
            broken: declaration.broken,
        };
        let body = match &declaration.body {
            syntax::Body::Struct { message, members } => {
                for (index, member) in members.iter().enumerate() {
                    match member {
                        syntax::Member::Field(field) => {
                            self.enter(&mut scope, field, index, false);
                        }
                        syntax::Member::Presence(presence) => {
                            for (_, field) in &presence.slots {
                                self.enter(&mut scope, field, index, true);
                            }
                        }
                    }
                }
                let members: Vec<Member> = members
                    .iter()
                    .enumerate()
                    .filter_map(|(index, member)| self.member(member, index, &mut scope))
                    .collect();
                self.measured_once(members_of(&members));
                self.checksums_in_a_circle(&members);
                Body::Struct {
                    message: *message,
                    members,
                }
            }
            syntax::Body::Chain(parts) => {
                for field in parts.iter().flat_map(|p| &p.fields) {
                    self.enter(&mut scope, field, 0, false);
                }
                if parts.is_empty() && !declaration.broken {
                    self.issues.add(
                        declaration.name.place,
                        format!("the chain `{}` has no parts", declaration.name.text),
                    );
                }
                let resolved = parts.iter().map(|part| Part {
                    at: part.place,
                    fields: part
                        .fields
                        .iter()
                        .filter_map(|f| self.field(f, &scope, Site::Part))
                        .collect(),
                });
                Body::Chain {
                    parts: resolved.collect(),
                }
            }
            // An encoding is not a type; `resolve` does not pass one.
            syntax::Body::Encoding(_) => Body::Chain { parts: Vec::new() },
        };
        TypeDeclaration {
            name: declaration.name.text.clone(),
            documentation: declaration.documentation.clone(),
            at: declaration.name.place,
            body,
            size_bits: None,
        }
    }

    fn enter(&mut self, scope: &mut Scope, field: &syntax::Field, member: usize, optional: bool) {
        let name = &field.name;
        if name.is("_") {
            return;
        }
        if let Some(first) = scope.entries.get(&name.text) {
            self.issues.add(
                name.place,
                format!(
                    "the field `{}` is declared twice (first at line {})",
                    name.text, first.place.line
                ),
            );
            return;
        }
        let entry = Entry {
            member,
            optional,
            array: matches!(field.ty.kind, syntax::TypeKind::Array(_, None)),
            place: name.place,
            selector: None,
        };
        scope.entries.insert(name.text.clone(), entry);
    }

    /// The field `name` refers to, always present; `None` when a mistake was recorded.
    pub(super) fn find(&mut self, name: &Name, scope: &Scope) -> Option<Entry> {
        match scope.entries.get(&name.text) {
            Some(entry) if entry.optional => {
                self.issues.add_expecting(
                    name.place,
                    format!("the field `{}` is optional (in a presence map)", name.text),
                    "a field that is always there",
                );
                None
            }
            Some(entry) => Some(entry.clone()),
            None => {
                if !scope.broken {
                    self.issues.add_expecting(
                        name.place,
                        format!("unknown field `{}`", name.text),
                        "a field of this struct",
                    );
                }
                None
            }
        }
    }

    fn member(
        &mut self,
        member: &syntax::Member,
        index: usize,
        scope: &mut Scope,
    ) -> Option<Member> {
        match member {
            syntax::Member::Field(written) => {
                let field = self.field(written, scope, Site::Member(index))?;
                let selects = field.ty == Type::Bool || integer(&field.ty).is_some();
                if selects
                    && field.scale.is_none()
                    && field.offset.is_none()
                    // Left out of the decoded value, and what they are computed from depends on the choice.
                    && !matches!(
                        field.derived,
                        Some(Derived::Length { .. } | Derived::Checksum { .. })
                    )
                    && let Some(entry) = field.name.as_ref().and_then(|n| scope.entries.get_mut(n))
                {
                    entry.selector = Some(field.ty.clone());
                }
                Some(Member::Field(field))
            }
            syntax::Member::Presence(written) => {
                Some(Member::Presence(self.presence(written, scope)?))
            }
        }
    }

    pub(super) fn field(
        &mut self,
        written: &syntax::Field,
        scope: &Scope,
        site: Site,
    ) -> Option<Field> {
        let before = self.issues.count();
        let ty = self.type_of(&written.ty, scope, site)?;
        let mut field = Field {
            name: Some(written.name.text.clone()),
            documentation: written.documentation.clone(),
            at: written.name.place,
            ty,
            constant: None,
            endian: None,
            scale: None,
            offset: None,
            unit: None,
            enumeration: Vec::new(),
            digits: None,
            derived: None,
            pairs: false,
        };
        if written.name.is("_") {
            field.name = None;
            self.spare(written, &field, site);
        } else {
            if let Some(enumeration) = &written.enumeration {
                field.enumeration = self.enumeration(enumeration, &field.ty);
            }
            self.constant(written, &mut field);
            self.annotations(written, &mut field, scope, site);
        }
        (self.issues.count() == before).then_some(field)
    }

    /// `_`: bits or bytes that say nothing, so there is nothing to say about them.
    fn spare(&mut self, written: &syntax::Field, field: &Field, site: Site) {
        let plain = written.enumeration.is_none()
            && written.constant.is_none()
            && written.annotations.is_empty();
        let sized = matches!(
            field.ty,
            Type::Unsigned(_) | Type::Bool | Type::Bytes(Some(_))
        );
        if !plain || !sized || site == Site::Optional {
            self.issues.add_expecting(
                field.at,
                "this cannot be a spare field",
                "`_: uN`, `_: bool` or `_: bytes(n)`, always present and with nothing after the type",
            );
        }
    }

    /// Checksums that cover each other, directly or through others: no value of them would be right.
    fn checksums_in_a_circle(&mut self, members: &[Member]) {
        let mut left: Vec<(usize, &Field, usize, usize)> = Vec::new();
        for (index, member) in members.iter().enumerate() {
            if let Member::Field(field) = member
                && let Some(Derived::Checksum { of, .. }) = &field.derived
                && let Region::Fields { from, to } = of
            {
                left.push((index, field, from.member, to.member));
            }
        }
        // Takes out, again and again, those that cover no other one that is left, and those that no other one covers.
        loop {
            let sums: Vec<(usize, usize, usize)> = left.iter().map(|s| (s.0, s.2, s.3)).collect();
            left.retain(|(own, _, from, to)| {
                sums.iter().any(|(place, ..)| (from..=to).contains(&place))
                    && sums.iter().any(|(_, from, to)| (from..=to).contains(&own))
            });
            if left.len() == sums.len() {
                break;
            }
        }
        if let Some((_, field, ..)) = left.first() {
            self.issues.add_expecting(
                field.at,
                "this checksum covers another one that covers it",
                "a checksum whose bytes do not depend on it",
            );
        }
    }

    /// Two fields of one kind that measure the same thing would have to agree; one of them is a mistake.
    fn measured_once<'f>(&mut self, fields: impl Iterator<Item = &'f Field>) {
        let mut seen = HashSet::new();
        for field in fields {
            let key = match &field.derived {
                Some(Derived::Count { of }) => ("count", Some((of.member, of.member))),
                Some(Derived::Length { of }) => match of {
                    Region::Whole => ("self", None),
                    Region::Rest => ("rest", None),
                    Region::Fields { from, to } => ("length", Some((from.member, to.member))),
                },
                _ => continue,
            };
            if !seen.insert(key) {
                self.issues.add(
                    field.at,
                    "another field of this struct already measures the same",
                );
            }
        }
    }
}

fn members_of(members: &[Member]) -> impl Iterator<Item = &Field> {
    members.iter().filter_map(|member| match member {
        Member::Field(field) => Some(field),
        Member::Presence(_) => None,
    })
}
