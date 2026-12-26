// Copyright (c) 2026 the Sarita project authors

//! A type may contain itself only when that ends: some value of it must be finite, and every way back to it must
//! pass a length, so that each level has fewer bytes than the one around it.

use std::collections::HashSet;

use super::fields;
use crate::error::{Issues, Place};
use crate::model::{Body, Derived, Member, Protocol, Region, Type, TypeDeclaration};

/// From one type to another it contains, and the field that does.
type Edge = (usize, Place);

pub(super) fn check(protocol: &Protocol, unsound: &mut HashSet<usize>, issues: &mut Issues) {
    let endless = endless(protocol);
    let direct: Vec<Vec<Edge>> = protocol
        .types
        .iter()
        .enumerate()
        .map(|(index, declared)| {
            let ends = endless.get(index).is_none_or(|e| !e);
            let edges = edges(declared).into_iter();
            // A type that has a finite value and measures itself bounds everything inside.
            edges
                .filter(|(_, _, measured)| !(ends && *measured))
                .map(|(to, at, _)| (to, at))
                .collect()
        })
        .collect();
    let mut open: Vec<bool> = vec![true; protocol.types.len()];
    // Leaves out what is on no cycle, reports the first type that is left, and starts again without it.
    for _ in 0..crate::limits::ERRORS {
        peel(&direct, &mut open);
        let Some(index) = open.iter().position(|on_cycle| *on_cycle) else {
            return;
        };
        for (other, on_cycle) in open.iter().enumerate() {
            if *on_cycle {
                unsound.insert(other);
            }
        }
        let edge = direct.get(index).into_iter().flatten();
        let back = edge.copied().find(|(to, _)| open.get(*to) == Some(&true));
        if let (Some(declared), Some((_, at))) = (protocol.types.get(index), back) {
            issues.add_expecting(
                at,
                format!("`{}` contains itself without a bound", declared.name),
                "an array, a presence map or a `match` on the way, inside something measured by `@length_of`",
            );
        }
        if let Some(entry) = open.get_mut(index) {
            *entry = false;
        }
    }
}

/// The types `declared` contains: index, field, and whether a length measures the field (or the whole type).
fn edges(declared: &TypeDeclaration) -> Vec<(usize, Place, bool)> {
    let mut measured = HashSet::new();
    let mut whole = false;
    for field in fields(&declared.body) {
        if let Some(Derived::Length { of }) = &field.derived {
            match of {
                Region::Whole => whole = true,
                Region::Fields { from, to } if from == to => {
                    measured.insert(to.name.as_str());
                }
                _ => {}
            }
        }
    }
    let mut edges = Vec::new();
    for field in fields(&declared.body) {
        let bounded = whole || field.name.as_deref().is_some_and(|n| measured.contains(n));
        named(&field.ty, &mut |to| edges.push((to, field.at, bounded)));
    }
    edges
}

fn named(ty: &Type, found: &mut impl FnMut(usize)) {
    match ty {
        Type::Named { index, .. } => found(*index),
        Type::Array { element, .. } => named(element, found),
        Type::Match { arms, .. } => arms.iter().for_each(|arm| named(&arm.ty, found)),
        _ => {}
    }
}

/// For each type, whether every value of it would go on forever.
fn endless(protocol: &Protocol) -> Vec<bool> {
    let mut endless = vec![true; protocol.types.len()];
    // Each round settles at least one type or is the last; both directions make chains of types quick.
    loop {
        let mut changed = false;
        let indices = 0..protocol.types.len();
        for index in indices.clone().chain(indices.rev()) {
            let Some(declared) = protocol.types.get(index) else {
                continue;
            };
            if endless.get(index) == Some(&true) && ends(&declared.body, &endless) {
                if let Some(entry) = endless.get_mut(index) {
                    *entry = false;
                }
                changed = true;
            }
        }
        if !changed {
            return endless;
        }
    }
}

fn ends(body: &Body, endless: &[bool]) -> bool {
    match body {
        Body::Chain { parts } => parts
            .iter()
            .flat_map(|p| &p.fields)
            .all(|f| type_ends(&f.ty, endless)),
        Body::Struct { members, .. } => members.iter().all(|member| match member {
            Member::Field(field) => type_ends(&field.ty, endless),
            Member::Presence(_) => true,
        }),
    }
}

fn type_ends(ty: &Type, endless: &[bool]) -> bool {
    match ty {
        Type::Named { index, .. } => endless.get(*index) != Some(&true),
        Type::Array { element, count } => count.is_none() || type_ends(element, endless),
        Type::Match { arms, .. } => {
            arms.is_empty() || arms.iter().any(|a| type_ends(&a.ty, endless))
        }
        _ => true,
    }
}

/// Clears `open` for every type that lies on no cycle of open types (nor between two).
fn peel(edges: &[Vec<Edge>], open: &mut [bool]) {
    let mut reversed: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    for (from, targets) in edges.iter().enumerate() {
        for (to, _) in targets {
            if let Some(sources) = reversed.get_mut(*to) {
                sources.push(from);
            }
        }
    }
    let forward: Vec<Vec<usize>> = edges
        .iter()
        .map(|targets| targets.iter().map(|(to, _)| *to).collect())
        .collect();
    peel_one_way(&forward, &reversed, open);
    peel_one_way(&reversed, &forward, open);
}

/// Clears `open` for every type without an open type in `outgoing`, again and again.
fn peel_one_way(outgoing: &[Vec<usize>], incoming: &[Vec<usize>], open: &mut [bool]) {
    let is_open = |open: &[bool], index: usize| open.get(index) == Some(&true);
    let mut left: Vec<usize> = outgoing
        .iter()
        .map(|targets| targets.iter().filter(|t| is_open(open, **t)).count())
        .collect();
    let mut ready: Vec<usize> = (0..outgoing.len())
        .filter(|i| is_open(open, *i) && left.get(*i) == Some(&0))
        .collect();
    while let Some(index) = ready.pop() {
        if let Some(entry) = open.get_mut(index) {
            *entry = false;
        }
        for source in incoming.get(index).into_iter().flatten() {
            if let Some(count) = left.get_mut(*source) {
                *count = count.saturating_sub(1);
                if *count == 0 && is_open(open, *source) {
                    ready.push(*source);
                }
            }
        }
    }
}
