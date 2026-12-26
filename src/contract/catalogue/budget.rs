// Copyright (c) 2026 the Sarita project authors

//! How much of a catalogue may still be written, so that a small document cannot ask for a large answer.

use super::{MAX_ANSWER_BYTES, MAX_ENTRY_BYTES};

/// What one field or one step costs at least.
const STEP: usize = 64;

/// Why a field is not expanded once an entry is full.
pub(super) const TOO_LARGE: &str = "the entry is too large to list all of its fields";

/// The bytes left, for one entry and for all.
#[derive(Debug)]
pub(super) struct Budget {
    entry: usize,
    all: usize,
}

impl Budget {
    pub(super) fn new() -> Budget {
        Budget {
            entry: MAX_ENTRY_BYTES,
            all: MAX_ANSWER_BYTES,
        }
    }

    /// Starts the next entry; `false` when there is no room for another one.
    pub(super) fn next_entry(&mut self) -> bool {
        self.entry = MAX_ENTRY_BYTES;
        self.all > 0
    }

    /// Takes the cost of a step and `bytes`; `false` when the entry is full.
    pub(super) fn spend(&mut self, bytes: usize) -> bool {
        let cost = bytes.saturating_add(STEP);
        self.all = self.all.saturating_sub(cost);
        self.entry = self.entry.saturating_sub(cost);
        self.entry > 0
    }
}
