// Copyright (c) 2026 the Sarita project authors

//! What counts, lengths and checksums say about other fields, and whether it is so.

use super::super::bits::octets;
use super::super::checksum::checksum;
use super::{Claim, DecodeReason, Decoder, Limit, Result, Seen, measure};
use crate::model::{Derived, Field, Region, Type};

impl Decoder<'_> {
    /// Keeps what a count, length or checksum says about other members.
    pub(super) fn derived(
        &mut self,
        derived: &Derived,
        claim: usize,
        start: usize,
        whole: &mut Limit,
        seen: &mut Seen,
    ) -> Result<()> {
        let message = self.message_end();
        match derived {
            Derived::Count { of } => seen.counts.push((of.member, claim)),
            Derived::Length { of } => match of {
                Region::Fields { from, to } => seen.ranges.push((from.member, to.member, claim)),
                Region::Whole => {
                    // Whatever other lengths around this field measure ends before the struct does, or with it.
                    *whole = self.bound(claim, start, *whole)?;
                    // The message itself is all the bytes there are.
                    if self.depth == 1 {
                        self.ends_at(whole.end)?;
                        self.ends(claim, start, whole.end, message)?;
                    }
                }
                Region::Rest => {
                    let all = Limit {
                        end: message,
                        claim: None,
                    };
                    let after = self.position;
                    let rest = self.bound(claim, after, all)?;
                    self.ends_at(rest.end)?;
                    self.ends(claim, after, rest.end, message)?;
                }
            },
            Derived::Checksum { algorithm, of } => {
                if let Region::Fields { from, to } = of {
                    let sum = (claim, *algorithm, from.member, to.member);
                    seen.sums.push(sum);
                }
            }
        }
        Ok(())
    }

    /// Compares the checksums of a struct with what they cover.
    pub(super) fn checksums(&self, seen: &Seen) -> Result<()> {
        for &(claim, algorithm, from, to) in &seen.sums {
            let from = seen.places.get(from).map_or(0, |p| p.0);
            let to = seen.places.get(to).map_or(0, |p| p.1);
            let covered = octets(self.bytes, self.order(None), from, to);
            let Some(computed) = checksum(algorithm, &covered) else {
                continue; // the model lists no others
            };
            if self.claims.get(claim).is_some_and(|c| c.stated != computed) {
                let digits = algorithm.bits as usize / 4;
                return Err(self.disagrees(claim, |stated| DecodeReason::Checksum {
                    algorithm: algorithm.name,
                    stated: format!("{stated:0digits$x}"),
                    computed: format!("{computed:0digits$x}"),
                }));
            }
        }
        Ok(())
    }

    /// Reads a count or length and keeps it.
    pub(super) fn claim(&mut self, field: &Field, limit: Limit) -> Result<usize> {
        let position = self.position;
        let stated = match field.ty {
            Type::Unsigned(width) => self.number(width, field.endian, limit)?,
            _ => 0, // the model has unsigned derived fields only
        };
        self.raw = stated.into();
        self.claims.push(Claim {
            path: self.path.text(),
            position,
            stated,
        });
        Ok(self.claims.len() - 1)
    }

    /// The limit that a length sets on what starts at `start`, within the limit `outer`.
    pub(super) fn bound(&self, claim: usize, start: usize, outer: Limit) -> Result<Limit> {
        let stated = self.claims.get(claim).map_or(0, |c| c.stated);
        let bits = usize::try_from(stated).unwrap_or(usize::MAX);
        let mut end = start.saturating_add(bits.saturating_mul(8));
        if self.stream.is_some() {
            end = end.min(self.message_end()); // too long for any stream: whoever reads it has a limit
        }
        if end > outer.end {
            let problem = format!("only {} are there", measure(outer.end - start));
            return Err(self.mismeasured(claim, problem));
        }
        if end < self.position {
            let problem = format!("{} are read already", measure(self.position - start));
            return Err(self.mismeasured(claim, problem));
        }
        Ok(Limit {
            end,
            claim: Some(claim),
        })
    }

    /// Checks that the end which a length gives is the end of the message.
    pub(super) fn ends(
        &self,
        claim: usize,
        start: usize,
        end: usize,
        message: usize,
    ) -> Result<()> {
        if end == message {
            return Ok(());
        }
        let problem = format!("{} are there", measure(message - start));
        Err(self.mismeasured(claim, problem))
    }

    /// Checks that everything up to a length's end has been read.
    pub(super) fn reached(&self, bound: Limit) -> Result<()> {
        match bound.claim {
            Some(claim) if self.position < bound.end => {
                let left = measure(bound.end - self.position);
                Err(self.mismeasured(claim, format!("what it measures ends {left} earlier")))
            }
            _ => Ok(()),
        }
    }
}
