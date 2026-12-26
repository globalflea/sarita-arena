// Copyright (c) 2026 the Sarita project authors

//! `presence(bits: 7, extended) { slot => name: Type, … }`.

use super::Resolver;
use super::fields::{Scope, Site};
use crate::limits;
use crate::model::{Presence, Slot};
use crate::syntax::{self, Number};

impl Resolver<'_> {
    pub(super) fn presence(
        &mut self,
        written: &syntax::Presence,
        scope: &Scope,
    ) -> Option<Presence> {
        let (bits, extended) = self.bitmap(written)?;
        let highest = if extended {
            limits::EXTENDED_SLOTS
        } else {
            bits
        };
        if written.slots.is_empty() {
            self.issues
                .add(written.place, "a presence map without members");
        }
        let mut slots: Vec<Slot> = Vec::new();
        for (number, field) in &written.slots {
            let slot = number
                .value
                .as_whole()
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| (1..=highest).contains(v));
            let field = self.field(field, scope, Site::Optional);
            let Some(slot) = slot else {
                self.issues.add_expecting(
                    number.place,
                    format!("slot {} is out of range", number.value),
                    format!("a whole number from 1 to {highest}"),
                );
                continue;
            };
            if let Some(last) = slots.last().map(|s| s.slot).filter(|last| *last >= slot) {
                let twice = slots.iter().any(|s| s.slot == slot);
                self.issues.add_expecting(
                    number.place,
                    if twice {
                        format!("slot {slot} is used twice")
                    } else {
                        format!("slot {slot} comes after slot {last}")
                    },
                    "slots in ascending order (members follow the bitmap in slot order)",
                );
                if twice {
                    continue;
                }
            }
            if let Some(field) = field {
                slots.push(Slot { slot, field });
            }
        }
        Some(Presence {
            at: written.place,
            bits,
            extended,
            slots,
        })
    }

    /// `bits: 7, extended`, `bits: n` or `bytes: n`: the presence bits, and whether the map is extended.
    fn bitmap(&mut self, written: &syntax::Presence) -> Option<(u32, bool)> {
        let forms = "`bits: 7, extended`, `bits: n` or `bytes: n`";
        let whole = |n: &Number| n.value.as_whole().and_then(|v| u32::try_from(v).ok());
        let (bits, extended) = match written.parameters.as_slice() {
            [(size, Some(n)), (word, None)] if size.is("bits") && word.is("extended") => {
                (whole(n).filter(|b| *b == 7), true)
            }
            [(size, Some(n))] if size.is("bits") => (whole(n), false),
            [(size, Some(n))] if size.is("bytes") => {
                (whole(n).and_then(|b| b.checked_mul(8)), false)
            }
            _ => {
                self.issues.add_expecting(
                    written.place,
                    "this is not a presence map's bitmap",
                    forms,
                );
                return None;
            }
        };
        let bits = bits.filter(|b| (1..=limits::BITMAP_BITS).contains(b));
        if bits.is_none() {
            let place = written
                .parameters
                .first()
                .map_or(written.place, |(name, n)| n.map_or(name.place, |n| n.place));
            self.issues.add_expecting(
                place,
                "the size of the bitmap is out of range",
                format!("{forms}, at most {} bits", limits::BITMAP_BITS),
            );
        }
        Some((bits?, extended))
    }
}
