// Copyright (c) 2026 the Sarita project authors

//! The messages that a type can hold, for the error about a name that is none of them.

use std::collections::BTreeSet;

use super::error::EncodeReason;
use super::is_message;
use crate::model::{Body, Member, Protocol, Type};

/// The most messages that an error lists.
const LISTED: usize = 12;
/// The longest name for which a similar one is looked for.
const LONGEST: usize = 64;

/// Why nothing in the type `root` can be the message `name`.
pub(super) fn none(protocol: &Protocol, root: usize, name: &str) -> EncodeReason {
    let named = |index: &usize| protocol.types.get(*index).map(|t| t.name.clone());
    EncodeReason::NoSuchMessage {
        name: name.to_owned(),
        ty: named(&root).unwrap_or_default(),
        holds: held(protocol, root).iter().filter_map(named).collect(),
    }
}

/// The types that a message's name can choose in the type `root` (the arms outside arrays, as the encoder looks for them),
/// and `root` itself when it is a `message`; by their index, which is the order written.
pub(super) fn held(protocol: &Protocol, root: usize) -> BTreeSet<usize> {
    let mut held: BTreeSet<usize> = is_message(protocol, root)
        .then_some(root)
        .into_iter()
        .collect();
    let (mut seen, mut left) = (BTreeSet::from([root]), vec![root]);
    while let Some(index) = left.pop() {
        let Some(Body::Struct { members, .. }) = protocol.types.get(index).map(|t| &t.body) else {
            continue; // the parts of a chain have no choices
        };
        let mut inside = Vec::new();
        for member in members {
            match member {
                Member::Field(field) => match &field.ty {
                    Type::Match { arms, .. } => {
                        let arms = arms.iter().filter_map(|arm| index_of(&arm.ty));
                        inside.extend(arms.inspect(|arm| {
                            held.insert(*arm);
                        }));
                    }
                    ty => inside.extend(index_of(ty)),
                },
                Member::Presence(presence) => {
                    inside.extend(presence.slots.iter().filter_map(|s| index_of(&s.field.ty)));
                }
            }
        }
        left.extend(inside.into_iter().filter(|index| seen.insert(*index)));
    }
    held
}

fn index_of(ty: &Type) -> Option<usize> {
    match ty {
        Type::Named { index, .. } => Some(*index),
        _ => None,
    }
}

/// The text of [`EncodeReason::NoSuchMessage`].
pub(super) fn text(name: &str, ty: &str, holds: &[String]) -> String {
    let mut text = format!("`{name}` is not a message that type `{ty}` can hold");
    if holds.is_empty() {
        text.push_str(": it holds none");
        return text;
    }
    let names: Vec<String> = holds
        .iter()
        .take(LISTED)
        .map(|n| format!("`{n}`"))
        .collect();
    text.push_str(&format!(" (it holds {}", names.join(", ")));
    if holds.len() > LISTED {
        text.push_str(&format!(" and {} more", holds.len() - LISTED));
    }
    text.push(')');
    if let Some(similar) = similar(name, holds) {
        text.push_str(&format!("; did you mean `{similar}`?"));
    }
    text
}

/// The name nearest to a mistyped one, when no more than a third of its letters differ, and at most three.
fn similar<'a>(name: &str, names: &'a [String]) -> Option<&'a String> {
    let length = name.chars().count();
    let most = (length / 3).min(3);
    let near = names
        .iter()
        .filter(|n| length <= LONGEST && n.chars().count().abs_diff(length) <= most)
        .map(|n| (distance(name, n), n));
    let (letters, nearest) = near.min_by_key(|(letters, _)| *letters)?;
    (letters <= most).then_some(nearest)
}

/// How many letters have to be put in, taken out or replaced to make one text of the other.
fn distance(one: &str, other: &str) -> usize {
    let mut row: Vec<usize> = (0..=other.chars().count()).collect();
    for (at, a) in one.chars().enumerate() {
        let (mut left, mut above_left) = (at + 1, at);
        row.iter_mut().take(1).for_each(|first| *first = left);
        for (cell, b) in row.iter_mut().skip(1).zip(other.chars()) {
            let above = *cell;
            left = (above_left + usize::from(a != b))
                .min(above + 1)
                .min(left + 1);
            above_left = above;
            *cell = left;
        }
    }
    row.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{distance, similar};

    #[test]
    fn a_similar_name_is_one_with_few_other_letters() {
        assert_eq!(distance("Read", "Read"), 0);
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("Raed", "Read"), 2);
        assert_eq!(distance("Write", ""), 5);
        let names = ["ReadRequest", "WriteRequest", "Go"].map(String::from);
        let found = |name: &str| similar(name, &names).map(String::as_str);
        assert_eq!(found("ReadRequst"), Some("ReadRequest"));
        assert_eq!(found("Wirterequest"), Some("WriteRequest"));
        assert_eq!(found("Reset"), None);
        assert_eq!(found("No"), None, "one letter of two is another name");
        assert_eq!(found(""), None);
    }
}
