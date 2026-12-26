// Copyright (c) 2026 the Sarita project authors

//! `encoding Name { 1..=26 => 'A'..='Z', … }`.

use super::Resolver;
use crate::model::{CodeRange, Encoding};
use crate::syntax::{Body, Codes, Declaration};

impl Resolver<'_> {
    pub(super) fn encoding(&mut self, declaration: &Declaration) -> Encoding {
        let Body::Encoding(written) = &declaration.body else {
            return built(declaration, Vec::new());
        };
        if written.is_empty() && !declaration.broken {
            self.issues.add(
                declaration.name.place,
                format!("the encoding `{}` has no codes", declaration.name.text),
            );
        }
        let codes: Vec<(CodeRange, &Codes)> = written
            .iter()
            .filter_map(|codes| Some((self.codes(codes)?, codes)))
            .collect();
        // Overlaps: in order of the codes (or the characters), each range against the furthest end before it.
        let mut by_code: Vec<_> = codes
            .iter()
            .map(|(r, w)| (r.from, r.to, w.from.place))
            .collect();
        self.overlaps(&mut by_code, |n| format!("the code {n}"));
        let mut by_character: Vec<_> = codes
            .iter()
            .map(|(r, w)| {
                let first = u32::from(r.first);
                let last = first.saturating_add(r.to.saturating_sub(r.from));
                (first, last, w.characters_place)
            })
            .collect();
        self.overlaps(&mut by_character, |n| {
            format!(
                "the character '{}'",
                char::from_u32(n).unwrap_or(' ').escape_debug()
            )
        });
        built(
            declaration,
            codes.into_iter().map(|(range, _)| range).collect(),
        )
    }

    fn codes(&mut self, codes: &Codes) -> Option<CodeRange> {
        let mut ends = [0u32; 2];
        for (end, number) in ends.iter_mut().zip([&codes.from, &codes.to]) {
            let value = number.value.as_whole().and_then(|v| u32::try_from(v).ok());
            let Some(value) = value else {
                self.issues.add_expecting(
                    number.place,
                    format!("the code {}", number.value),
                    "a whole number from 0 to 4294967295",
                );
                return None;
            };
            *end = value;
        }
        let [from, to] = ends;
        if from > to {
            self.issues.add(
                codes.from.place,
                format!("the range {from}..={to} is backwards"),
            );
            return None;
        }
        let (first, last) = codes.characters;
        // Characters in a row; the gap in Unicode's numbering is no character.
        let in_a_row = u32::from(last).checked_sub(u32::from(first));
        let gap = first < '\u{E000}' && last >= '\u{E000}';
        if in_a_row != Some(to.saturating_sub(from)) || gap {
            self.issues.add_expecting(
                codes.characters_place,
                "the codes and the characters are not equally many",
                format!(
                    "{} characters in a row",
                    u64::from(to.saturating_sub(from)).saturating_add(1)
                ),
            );
            return None;
        }
        Some(CodeRange { from, to, first })
    }

    fn overlaps(
        &mut self,
        ranges: &mut [(u32, u32, crate::error::Place)],
        what: impl Fn(u32) -> String,
    ) {
        ranges.sort_unstable();
        let mut end: Option<(u32, crate::error::Place)> = None;
        for (from, to, place) in ranges.iter().copied() {
            if let Some((_, earlier)) = end.filter(|(end, _)| from <= *end) {
                // Reported at the one written later.
                self.issues.add(
                    place.max(earlier),
                    format!("{} is given twice in this encoding", what(from)),
                );
            }
            if end.is_none_or(|(end, _)| to > end) {
                end = Some((to, place));
            }
        }
    }
}

fn built(declaration: &Declaration, codes: Vec<CodeRange>) -> Encoding {
    let largest = codes.iter().map(|c| c.to).max().unwrap_or(0);
    Encoding {
        name: declaration.name.text.clone(),
        documentation: declaration.documentation.clone(),
        at: declaration.name.place,
        bits: u32::BITS.saturating_sub(largest.leading_zeros()).max(1),
        codes,
    }
}
