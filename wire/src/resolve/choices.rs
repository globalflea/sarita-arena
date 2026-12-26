// Copyright (c) 2026 the Sarita project authors

//! `match`: the fields that decide, and the arms.

use super::Resolver;
use super::fields::{Scope, Site};
use super::types::{fits, integer, shown};
use crate::error::Place;
use crate::limits;
use crate::model::{Arm, FieldReference, Pattern, Type};
use crate::syntax::{self, Match, Number};

impl Resolver<'_> {
    pub(super) fn choice(
        &mut self,
        choice: &Match,
        place: Place,
        scope: &Scope,
        site: Site,
    ) -> Option<Type> {
        let Site::Member(own) = site else {
            self.issues.add_expecting(
                place,
                "a `match` cannot stand here",
                "a field of a struct (selectors are earlier fields of the same struct)",
            );
            return None;
        };
        let before = self.issues.count();
        let mut on = Vec::new();
        let mut selectors = Vec::new();
        for name in &choice.selectors {
            let Some(entry) = self.find(name, scope) else {
                continue;
            };
            if entry.member >= own {
                self.issues.add_expecting(
                    name.place,
                    format!("the selector `{}` is not an earlier field", name.text),
                    "a field declared before this one",
                );
            } else if entry.selector.is_none() {
                self.issues.add_expecting(
                    name.place,
                    format!("`{}` cannot select", name.text),
                    "an integer or `bool` field without `@scale`, `@offset`, `@length_of` or `@checksum`",
                );
            }
            on.push(FieldReference {
                name: name.text.clone(),
                member: entry.member,
            });
            selectors.push(entry.selector);
        }
        if choice.arms.is_empty() {
            self.issues.add(place, "a `match` without arms");
        }
        if let Some(extra) = choice.arms.get(limits::ARMS) {
            self.issues
                .add(extra.place, format!("more than {} arms", limits::ARMS));
            return None;
        }
        let known = selectors.len() == choice.selectors.len();
        let mut arms: Vec<Arm> = Vec::new();
        for written in &choice.arms {
            let ty = self.type_of(&written.ty, scope, Site::Nested);
            let patterns = if known {
                self.patterns(&written.patterns, &selectors)
            } else {
                None
            };
            let (Some(ty), Some(patterns)) = (ty, patterns) else {
                continue;
            };
            let arm = Arm {
                at: written.place,
                patterns,
                ty,
            };
            self.order(&arm, &arms);
            arms.push(arm);
        }
        (self.issues.count() == before).then_some(Type::Match { on, arms })
    }

    fn patterns(
        &mut self,
        written: &[syntax::Pattern],
        selectors: &[Option<Type>],
    ) -> Option<Vec<Pattern>> {
        let mut patterns = Vec::new();
        for (pattern, selector) in written.iter().zip(selectors) {
            patterns.push(match (pattern, selector) {
                // The selector itself is the mistake.
                (_, None) => return None,
                (syntax::Pattern::Any, _) => Pattern::Any,
                (syntax::Pattern::Flag(value, _), Some(Type::Bool)) => Pattern::Values {
                    from: i128::from(*value),
                    to: i128::from(*value),
                },
                (syntax::Pattern::Flag(_, place), Some(_)) => {
                    self.issues.add_expecting(
                        *place,
                        "the selector is not a `bool`",
                        "a number, a range `a..=b` or `_`",
                    );
                    return None;
                }
                (syntax::Pattern::Values(from, _), Some(Type::Bool)) => {
                    self.issues.add_expecting(
                        from.place,
                        "the selector is a `bool`",
                        "`true`, `false` or `_`",
                    );
                    return None;
                }
                (syntax::Pattern::Values(from, to), Some(ty)) => {
                    let from_value = self.selected(from, ty)?;
                    let to_value = self.selected(to, ty)?;
                    if from_value > to_value {
                        self.issues.add(
                            from.place,
                            format!("the range {from_value}..={to_value} is backwards"),
                        );
                        return None;
                    }
                    Pattern::Values {
                        from: from_value,
                        to: to_value,
                    }
                }
            });
        }
        Some(patterns)
    }

    fn selected(&mut self, number: &Number, ty: &Type) -> Option<i128> {
        let width = integer(ty)?;
        let value = number
            .value
            .as_whole()
            .filter(|v| fits(*v, width.0, width.1));
        if value.is_none() {
            self.issues.add(
                number.place,
                format!(
                    "{} does not fit the selector's `{}`",
                    number.value,
                    shown(width)
                ),
            );
        }
        value
    }

    /// Arms are told apart without looking at their order: `_` is last, no other two overlap.
    fn order(&mut self, arm: &Arm, earlier: &[Arm]) {
        let catches_all = |arm: &Arm| arm.patterns.iter().all(|p| *p == Pattern::Any);
        if earlier.last().is_some_and(catches_all) {
            self.issues.add(
                arm.at,
                "this arm is never reached: the one before it takes everything (`_` comes last)",
            );
        } else if !catches_all(arm)
            && let Some(other) = earlier.iter().find(|e| overlap(&e.patterns, &arm.patterns))
        {
            self.issues.add(
                arm.at,
                format!("this arm overlaps the one at line {}", other.at.line),
            );
        }
    }
}

fn overlap(one: &[Pattern], other: &[Pattern]) -> bool {
    one.iter().zip(other).all(|pair| match pair {
        (Pattern::Values { from: a, to: b }, Pattern::Values { from: c, to: d }) => {
            a <= d && c <= b
        }
        _ => true,
    })
}
