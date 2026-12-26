// Copyright (c) 2026 the Sarita project authors

//! The fields of a described type.

use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::size_bits;
use sarita_arena_wire::model::{self, Body, Derived, Member, Region, Type};
use serde_json::json;

use super::super::budget::{Budget, TOO_LARGE};
use super::super::field::{Field, inside};
use super::super::{MAX_FIELD_DEPTH, shortened};
use super::values;

/// Walks through the type of one entry.
pub(super) struct Walker<'a, 'b> {
    pub(super) protocol: &'a Protocol,
    /// The message that the entry is, until a choice is made by it (as the encoder does).
    pub(super) message: Option<&'a str>,
    /// How many arrays are around what is read.
    pub(super) arrays: usize,
    /// The types being read, outermost first.
    open: Vec<usize>,
    budget: &'b mut Budget,
}

impl<'a, 'b> Walker<'a, 'b> {
    pub(super) fn new(protocol: &'a Protocol, message: &'a str, budget: &'b mut Budget) -> Self {
        Walker {
            protocol,
            message: Some(message),
            arrays: 0,
            open: Vec::new(),
            budget,
        }
    }

    /// The body that a value of the type `ty` is.
    pub(super) fn body(mut self, ty: &str) -> Field {
        let mut field = Field {
            required: true,
            ..Field::default()
        };
        match self.protocol.types.iter().position(|t| t.name == ty) {
            Some(index) => self.structure(index, &mut field),
            None => field.mark_raw("the description has no such type"),
        }
        field
    }

    /// Makes `field` an object with the fields of the type at `index`.
    fn structure(&mut self, index: usize, field: &mut Field) {
        field.kind = "object".to_owned();
        let Some(declared) = self.protocol.types.get(index) else {
            return; // the model names only types it has
        };
        if self.open.contains(&index) {
            field.recursive = true;
            field.mark_raw(format!("it holds itself ({})", declared.name));
            return;
        }
        if self.open.len().saturating_add(self.arrays) >= MAX_FIELD_DEPTH {
            field.mark_raw(format!("nested more than {MAX_FIELD_DEPTH} levels deep"));
            return;
        }
        self.open.push(index);
        match &declared.body {
            Body::Struct { members, .. } => self.members(members, field),
            Body::Chain { parts } => {
                for (at, part) in parts.iter().enumerate() {
                    for one in &part.fields {
                        // The parts after the first are there when one of their fields is given.
                        let mut inner = self.field(one, &field.path);
                        inner.required &= at == 0;
                        inner.put("part", at.saturating_add(1));
                        push(field, one, inner);
                    }
                }
            }
        }
        self.open.pop();
        if !self.budget.spend(field.path.len()) {
            field.mark_raw(TOO_LARGE);
        }
    }

    fn members(&mut self, members: &'a [Member], field: &mut Field) {
        let mut choices = self.choices(members);
        for (at, member) in members.iter().enumerate() {
            match member {
                Member::Field(one) => {
                    let mut inner = match choices.arms.remove(&at) {
                        Some(arm) => self.chosen(one, arm, &field.path),
                        None => self.field(one, &field.path),
                    };
                    if let Type::Match { on, arms } = &one.ty
                        && inner.choice.is_none()
                    {
                        self.alternatives(members, on, arms, one, &mut inner);
                    }
                    if let Some(selects) = choices.selectors.remove(&at) {
                        selects.apply(&mut inner);
                    }
                    push(field, one, inner);
                }
                Member::Presence(presence) => {
                    for slot in &presence.slots {
                        let before = self.message;
                        let mut inner = self.field(&slot.field, &field.path);
                        // Optional, unless the message of the entry is in it.
                        inner.required = before != self.message;
                        push(field, &slot.field, inner);
                    }
                }
            }
        }
        limits(members, field);
    }

    /// The field `one` inside the object at `path`.
    pub(super) fn field(&mut self, one: &'a model::Field, path: &str) -> Field {
        self.typed(one, &one.ty, path)
    }

    /// The field `one` with the type `ty`, which is its own or that of an arm.
    pub(super) fn typed(&mut self, one: &'a model::Field, ty: &'a Type, path: &str) -> Field {
        let name = one.name.as_deref().unwrap_or_default();
        let mut field = Field {
            name: Some(name.to_owned()),
            path: inside(path, name),
            required: one.constant.is_none() && one.derived.is_none(),
            ..Field::default()
        };
        if let Some(text) = &one.documentation {
            field.put("description", shortened(text));
        }
        if one.pairs {
            // A run gives it a value when it is left out; the codec alone needs one.
            field.put("pairs", true);
            field.required = false;
        }
        self.ty(one, ty, &mut field);
        if let Some(derived) = values::derived(one) {
            field.put("derived", derived);
        }
        let text = field.details.get("description").and_then(|d| d.as_str());
        let bytes = text.map_or(0, str::len).saturating_add(field.path.len());
        let names = one.enumeration.len().saturating_mul(32);
        if !self.budget.spend(bytes.saturating_add(names)) {
            field.mark_raw(TOO_LARGE);
        }
        field
    }

    /// Fills in what the type says.
    fn ty(&mut self, one: &'a model::Field, ty: &'a Type, field: &mut Field) {
        match ty {
            Type::Array { element, count } => {
                field.kind = "array".to_owned();
                if let Some(count) = count {
                    field.put("minItems", *count);
                    field.put("maxItems", *count);
                } else if let Some(bits) = size_bits(self.protocol, element)
                    && bits % 8 != 0
                {
                    // Elements that fill no whole bytes: so many together do.
                    let shift = bits.trailing_zeros().min(3);
                    field.put("itemsMultipleOf", 8u32 >> shift);
                }
                if self.open.len().saturating_add(self.arrays) >= MAX_FIELD_DEPTH {
                    field.mark_raw(format!("nested more than {MAX_FIELD_DEPTH} levels deep"));
                    return;
                }
                let mut item = Field {
                    path: format!("{}[]", field.path),
                    ..Field::default()
                };
                self.arrays = self.arrays.saturating_add(1);
                self.ty(one, element, &mut item);
                self.arrays = self.arrays.saturating_sub(1);
                field.item = Some(Box::new(item));
            }
            Type::Named { index, .. } => self.structure(*index, field),
            Type::Match { .. } => field.kind = "choice".to_owned(),
            simple => values::simple(self.protocol, one, simple, field),
        }
    }
}

/// Adds the field `one` to an object; a spare has no name and is not shown.
fn push(object: &mut Field, one: &model::Field, field: Field) {
    if one.name.is_some() {
        object.fields.push(field);
    }
}

/// What counts and lengths allow: a count of eight bits, at most 255 items.
fn limits(members: &[Member], object: &mut Field) {
    for member in members {
        let Member::Field(field) = member else {
            continue;
        };
        let (Type::Unsigned(bits), Some(derived)) = (&field.ty, &field.derived) else {
            continue;
        };
        let Some(most) = 1u64.checked_shl(*bits).map(|n| n.saturating_sub(1)) else {
            continue;
        };
        let (name, key, most) = match derived {
            Derived::Count { of } => (&of.name, "maxItems", most),
            Derived::Length {
                of: Region::Fields { from, to },
            } if from == to => (&from.name, "maxLength", most.saturating_mul(2)),
            _ => continue,
        };
        let mut fields = object.fields.iter_mut();
        let Some(limited) = fields.find(|f| f.name.as_ref() == Some(name)) else {
            continue;
        };
        let fits = match key {
            "maxItems" => limited.kind == "array",
            _ => limited.detail("format") == Some(&json!("hex")),
        };
        if fits && limited.detail(key).is_none() {
            limited.put(key, most);
        }
    }
}
