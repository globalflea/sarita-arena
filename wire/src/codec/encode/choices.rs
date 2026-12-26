// Copyright (c) 2026 the Sarita project authors

//! Which arm of each `match` of a struct is written, and the deciding fields that follow from it.

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::super::error::EncodeReason;
use super::super::{holds, selectors};
use super::{Encoder, Result, count};
use crate::model::{Arm, Constant, Derived, Field, FieldReference, Member, Pattern, Type};

/// The choices in one struct.
#[derive(Default)]
pub(super) struct Choices<'a> {
    /// The type of the arm, by the name of the field.
    pub(super) arms: HashMap<&'a str, &'a Type>,
    /// The raw values of deciding fields that were not given, by member.
    pub(super) derived: HashMap<usize, i128>,
}

impl<'a> Encoder<'a> {
    pub(super) fn choices(
        &mut self,
        members: &'a [Member],
        object: &Map<String, Value>,
    ) -> Result<Choices<'a>> {
        let mut choices = Choices::default();
        let mut others = Vec::new();
        // First those that the named message decides: other choices may be by the same fields.
        for member in members {
            let Member::Field(field) = member else {
                continue; // no choice is optional
            };
            let Type::Match { on, arms } = &field.ty else {
                continue;
            };
            let Some(name) = field.name.as_deref() else {
                continue;
            };
            if !object.contains_key(name) {
                continue; // absent, or missing: reported when it is written
            }
            let wanted: Vec<&Arm> = match self.message {
                Some(message) if self.arrays == 0 && !self.used => {
                    let is =
                        |a: &&Arm| matches!(&a.ty, Type::Named { name, .. } if name == message);
                    arms.iter().filter(is).collect()
                }
                _ => Vec::new(),
            };
            if wanted.is_empty() {
                others.push((name, on, arms));
                continue;
            }
            let arm = self.wanted(&wanted, on, members, object, &mut choices)?;
            choices.arms.insert(name, &arm.ty);
            self.used = true;
        }
        for (name, on, arms) in others {
            let mut values = Vec::with_capacity(on.len());
            for selector in on {
                let raw = self.selector(selector, members, object, &choices)?;
                let needed = "it decides which arm is written; give it, or name the message";
                values.push(raw.ok_or_else(|| self.needed(selector, needed))?);
            }
            let Some(arm) = arms.iter().find(|a| holds(a, &values)) else {
                self.path.field(Some(name));
                return Err(self.fail(EncodeReason::NoArm(selectors(on, &values))));
            };
            choices.arms.insert(name, &arm.ty);
        }
        Ok(choices)
    }

    /// The arm of the named message. Deciding fields that are given may contradict it.
    fn wanted(
        &mut self,
        arms: &[&'a Arm],
        on: &'a [FieldReference],
        members: &'a [Member],
        object: &Map<String, Value>,
        choices: &mut Choices<'a>,
    ) -> Result<&'a Arm> {
        let mut raws = Vec::with_capacity(on.len());
        for selector in on {
            raws.push(self.selector(selector, members, object, choices)?);
        }
        let given: Option<Vec<i128>> = raws.iter().copied().collect();
        if let Some(values) = given {
            let right = arms.iter().find(|a| holds(a, &values)).or(arms.first());
            return right
                .copied()
                .ok_or_else(|| self.fail(EncodeReason::Missing));
        }
        let missing = on.iter().zip(&raws).find(|(_, raw)| raw.is_none());
        let [arm] = arms else {
            let several = "several arms have this message, so its name does not tell the value";
            return Err(match missing {
                Some((selector, _)) => self.needed(selector, several),
                None => self.fail(EncodeReason::Missing),
            });
        };
        for ((selector, raw), pattern) in on.iter().zip(raws).zip(&arm.patterns) {
            match pattern {
                _ if raw.is_some() => {}
                Pattern::Values { from, to } if from == to => {
                    choices.derived.insert(selector.member, *from);
                }
                _ => {
                    let several = "the arm of this message has more than one value";
                    return Err(self.needed(selector, several));
                }
            }
        }
        Ok(arm)
    }

    /// The raw value of a deciding field, as far as it is known.
    fn selector(
        &mut self,
        selector: &'a FieldReference,
        members: &'a [Member],
        object: &Map<String, Value>,
        choices: &Choices<'a>,
    ) -> Result<Option<i128>> {
        if let Some(raw) = choices.derived.get(&selector.member) {
            return Ok(Some(*raw));
        }
        let Some(Member::Field(field)) = members.get(selector.member) else {
            return Ok(None);
        };
        if let Some(value) = object.get(&selector.name) {
            self.path.field(Some(&selector.name));
            let raw = self.raw(field, value)?;
            self.path.leave();
            return Ok(Some(raw));
        }
        Ok(match (&field.constant, &field.derived) {
            (Some(Constant::Integer(raw)), _) => Some(*raw),
            (Some(Constant::Flag(set)), _) => Some((*set).into()),
            (_, Some(Derived::Count { of })) => i128::try_from(count(object, &of.name)).ok(),
            _ => None,
        })
    }

    /// The raw value of a given integer or flag.
    fn raw(&self, field: &Field, value: &Value) -> Result<i128> {
        match (&field.ty, value) {
            (Type::Unsigned(width), _) => self.integer(*width, false, field, value),
            (Type::Signed(width), _) => self.integer(*width, true, field, value),
            (_, Value::Bool(set)) => Ok((*set).into()),
            _ => Err(self.wrong("true or false", value)),
        }
    }

    fn needed(&mut self, selector: &'a FieldReference, why: &'static str) -> super::EncodeError {
        self.path.field(Some(&selector.name));
        self.fail(EncodeReason::Selector(why))
    }
}
