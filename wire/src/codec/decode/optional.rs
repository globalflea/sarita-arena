// Copyright (c) 2026 the Sarita project authors

//! Fields that may be absent: presence maps and chains.

use serde_json::{Map, Value};

use super::super::is_given;
use super::{DecodeReason, Decoder, Limit, Result};
use crate::model::{Part, Presence};

impl<'a> Decoder<'a> {
    /// A presence map and the fields it announces.
    pub(super) fn presence(
        &mut self,
        presence: &'a Presence,
        limit: Limit,
        object: &mut Map<String, Value>,
    ) -> Result<()> {
        let mut present = Vec::new();
        let mut slot = 0;
        loop {
            let (first, before) = (self.position, present.len());
            for _ in 0..presence.bits {
                slot += 1;
                let position = self.position;
                if self.number(1, None, limit)? == 0 {
                    continue;
                }
                let Some(known) = presence.slots.iter().find(|s| s.slot == slot) else {
                    let reason = format!("slot {slot} is set, but the description has none");
                    return Err(self.fail(position, DecodeReason::OutOfRange(reason)));
                };
                present.push(known);
            }
            if !presence.extended || self.number(1, None, limit)? == 0 {
                if slot > presence.bits && present.len() == before {
                    let text = "the presence map is longer than needed".to_owned();
                    self.note(first, text);
                }
                break;
            }
        }
        for slot in present {
            self.path.field(slot.field.name.as_deref());
            self.field(&slot.field, None, &[], limit, object)?;
            self.path.leave();
        }
        Ok(())
    }

    /// The parts of a chain, as long as each says that another follows.
    pub(super) fn chain(
        &mut self,
        parts: &'a [Part],
        limit: Limit,
        object: &mut Map<String, Value>,
    ) -> Result<()> {
        let mut unnamed = None; // the first of the last parts that leave nothing in the object
        for (at, part) in parts.iter().enumerate() {
            let start = self.position;
            for field in &part.fields {
                self.path.field(field.name.as_deref());
                self.field(field, None, &[], limit, object)?;
                self.path.leave();
            }
            if at > 0 && !part.fields.iter().any(is_given) {
                unnamed = unnamed.or(Some(start));
            } else {
                unnamed = None;
            }
            let position = self.position;
            if self.number(1, None, limit)? == 0 {
                if let Some(start) = unnamed {
                    let text = "a part without a value of its own ends the chain".to_owned();
                    self.note(start, text);
                }
                return Ok(());
            }
            if at + 1 == parts.len() {
                let reason = "another part should follow, but the description has none".to_owned();
                return Err(self.fail(position, DecodeReason::OutOfRange(reason)));
            }
        }
        Ok(())
    }
}
