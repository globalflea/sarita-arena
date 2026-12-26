// Copyright (c) 2026 the Sarita project authors

//! Choices (`match`): the arm that the entry's message takes, as the encoder takes it, and the other forms with the
//! values that select them.

use std::collections::HashMap;

use sarita_arena_wire::codec::shown;
use sarita_arena_wire::model::{self, Arm, FieldReference, Member, Pattern, TextEncoding, Type};
use serde_json::{Map, Value as Json};

use super::super::field::{Alternative, Choice, Field};
use super::fields::Walker;
use super::values::range;

/// The most combinations of deciding values tried for one arm.
const MAX_TRIED: usize = 2000;

/// What the entry's message decides in one struct.
#[derive(Default)]
pub(super) struct Choices<'a> {
    /// The arm of each `match` that the message names, by the member's place.
    pub(super) arms: HashMap<usize, Chosen<'a>>,
    /// The deciding fields of those, by the member's place.
    pub(super) selectors: HashMap<usize, Selects>,
}

/// An arm that the message names.
pub(super) struct Chosen<'a> {
    on: &'a [FieldReference],
    arms: &'a [Arm],
    ty: &'a Type,
}

/// What a deciding field must be for the message of the entry.
pub(super) struct Selects {
    /// The one value, or the first, as the field shows it.
    default: Option<Json>,
    /// The ends of the values, when they are a range of numbers.
    ends: Option<(Json, Json)>,
    /// Whether it has to be given: the encoder knows it only when a single value fits.
    required: bool,
}

impl Selects {
    pub(super) fn apply(self, field: &mut Field) {
        if field.detail("derived").is_some() {
            return;
        }
        field.required = self.required;
        if let Some(default) = self.default {
            field.put("default", default);
        }
        if let Some((from, to)) = self.ends {
            field.put("minimum", from);
            field.put("maximum", to);
        }
    }
}

impl<'a> Walker<'a, '_> {
    /// The arms that the entry's message takes in a struct, unless it took one further out or is inside an array.
    pub(super) fn choices(&mut self, members: &'a [Member]) -> Choices<'a> {
        let mut choices = Choices::default();
        for (at, member) in members.iter().enumerate() {
            let (Member::Field(one), Some(message)) = (member, self.message) else {
                continue;
            };
            let Type::Match { on, arms } = &one.ty else {
                continue;
            };
            let named = |arm: &&Arm| matches!(&arm.ty, Type::Named { name, .. } if name == message);
            let wanted: Vec<&Arm> = arms.iter().filter(named).collect();
            let (Some(first), 0) = (wanted.first(), self.arrays) else {
                continue;
            };
            for (place, selector) in on.iter().enumerate() {
                let Some(Member::Field(decides)) = members.get(selector.member) else {
                    continue;
                };
                let pattern = first.patterns.get(place).copied();
                let set = candidates(decides, arms, place, pattern);
                let single = matches!(pattern, Some(Pattern::Values { from, to }) if from == to);
                let ends = match pattern {
                    Some(Pattern::Values { from, to }) if from < to && wanted.len() == 1 => {
                        let numbers = decides.digits.is_none() && decides.enumeration.is_empty();
                        let increasing = decides.scale.is_none_or(|s| s.numerator() > 0);
                        let ends = (shown(decides, from), shown(decides, to));
                        (numbers && increasing && decides.ty != Type::Bool).then_some(ends)
                    }
                    _ => None,
                };
                let selects = Selects {
                    default: set.first().map(|raw| shown(decides, *raw)),
                    ends,
                    required: !(single && wanted.len() == 1),
                };
                choices.selectors.insert(selector.member, selects);
            }
            let ty = &first.ty;
            choices.arms.insert(at, Chosen { on, arms, ty });
            self.message = None;
        }
        choices
    }

    /// The field `one` in the form of the chosen arm.
    pub(super) fn chosen(&mut self, one: &'a model::Field, arm: Chosen<'a>, path: &str) -> Field {
        let mut field = self.typed(one, arm.ty, path);
        let chosen = type_name(arm.ty);
        let mut others: Vec<String> = Vec::new();
        for name in arm.arms.iter().map(|arm| type_name(&arm.ty)) {
            if name != chosen && !others.contains(&name) {
                others.push(name);
            }
        }
        field.choice = Some(Choice {
            on: names(arm.on),
            chosen: Some(chosen),
            others,
            alternatives: Vec::new(),
        });
        field
    }

    /// Every form of the choice `field`.
    pub(super) fn alternatives(
        &mut self,
        members: &'a [Member],
        on: &'a [FieldReference],
        arms: &'a [Arm],
        one: &'a model::Field,
        field: &mut Field,
    ) {
        let mut deciding = Vec::new();
        for selector in on {
            match members.get(selector.member) {
                Some(Member::Field(decides)) => deciding.push(decides),
                _ => return field.mark_raw("a form cannot tell what decides this choice"),
            }
        }
        if deciding.iter().any(|field| field.derived.is_some()) {
            return field.mark_raw("a form cannot show a choice that a computed field decides");
        }
        let holder = field.path.rsplit_once('.').map_or("", |(holder, _)| holder);
        let holder = holder.to_owned();
        let mut alternatives = Vec::new();
        for (at, arm) in arms.iter().enumerate() {
            let earlier = arms.get(..at).unwrap_or_default();
            alternatives.push(Alternative {
                name: type_name(&arm.ty),
                set: selecting(&deciding, on, arm, earlier),
                field: self.typed(one, &arm.ty, &holder),
            });
        }
        if field.raw.is_none() {
            field.choice = Some(Choice {
                on: names(on),
                chosen: None,
                others: Vec::new(),
                alternatives,
            });
        }
    }
}

fn names(on: &[FieldReference]) -> Vec<String> {
    on.iter().map(|selector| selector.name.clone()).collect()
}

/// Raw values of a deciding field worth trying for a pattern: its lowest one, and the first after each arm's.
fn candidates(
    field: &model::Field,
    arms: &[Arm],
    place: usize,
    pattern: Option<Pattern>,
) -> Vec<i128> {
    let Some((lowest, highest)) = range(&field.ty) else {
        return Vec::new();
    };
    let (from, to) = match pattern {
        Some(Pattern::Values { from, to }) => (from.max(lowest), to.min(highest)),
        _ => (lowest, highest),
    };
    let after = arms.iter().filter_map(|arm| match arm.patterns.get(place) {
        Some(Pattern::Values { to, .. }) => to.checked_add(1),
        _ => None,
    });
    let mut found: Vec<i128> = std::iter::once(from).chain(after).collect();
    found.retain(|raw| (from..=to).contains(raw));
    found.sort_unstable();
    found.dedup();
    if let Some(model::Constant::Integer(raw)) = field.constant {
        found = vec![raw];
    } else if let Some(model::Constant::Flag(set)) = field.constant {
        found = vec![set.into()];
    }
    found
}

/// Values of the deciding fields for which `arm` is the first that fits; constants are checked and left out.
fn selecting(
    deciding: &[&model::Field],
    on: &[FieldReference],
    arm: &Arm,
    earlier: &[Arm],
) -> Option<Map<String, Json>> {
    let each: Vec<Vec<i128>> = deciding
        .iter()
        .enumerate()
        .map(|(place, field)| candidates(field, earlier, place, arm.patterns.get(place).copied()))
        .collect();
    let combinations = each.iter().map(Vec::len).fold(1, usize::saturating_mul);
    for number in 0..combinations.min(MAX_TRIED) {
        let mut rest = number;
        let mut values = Vec::new();
        for list in &each {
            values.push(*list.get(rest.checked_rem(list.len())?)?);
            rest = rest.checked_div(list.len())?;
        }
        if holds(arm, &values) && !earlier.iter().any(|arm| holds(arm, &values)) {
            let set = deciding.iter().zip(on).zip(&values);
            let set = set.filter(|((field, _), _)| field.constant.is_none());
            let set = set.map(|((field, on), raw)| (on.name.clone(), shown(field, *raw)));
            return Some(set.collect());
        }
    }
    None
}

fn holds(arm: &Arm, values: &[i128]) -> bool {
    let each = arm.patterns.iter().zip(values);
    let mut each = each.map(|(pattern, value)| match pattern {
        Pattern::Any => true,
        Pattern::Values { from, to } => (from..=to).contains(&value),
    });
    each.all(|fits| fits)
}

/// A type as a description writes it.
fn type_name(ty: &Type) -> String {
    match ty {
        Type::Unsigned(bits) => format!("u{bits}"),
        Type::Signed(bits) => format!("i{bits}"),
        Type::Bool => "bool".to_owned(),
        Type::Float(bits) => format!("f{bits}"),
        Type::Bytes(None) => "bytes".to_owned(),
        Type::Bytes(Some(length)) => format!("bytes({length})"),
        Type::Text { length, encoding } => match encoding {
            TextEncoding::Ascii => format!("text({length})"),
            TextEncoding::Utf8 => format!("text({length}, utf8)"),
            TextEncoding::Declared { name, .. } => format!("text({length}, {name})"),
        },
        Type::Array { element, count } => {
            let count = count.map_or(String::new(), |count| format!("; {count}"));
            format!("[{}{count}]", type_name(element))
        }
        Type::Named { name, .. } => name.clone(),
        Type::Match { .. } => "match".to_owned(),
    }
}
