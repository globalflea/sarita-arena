// Copyright (c) 2026 the Sarita project authors

//! What can be said about the size of something before any bytes are seen, and how that adds up.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Size {
    /// Not worked out yet.
    Pending,
    /// Every value has this many bits.
    Fixed(u64),
    Varies,
}

/// The shape of a type, a field or a run of fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) size: Size,
    /// The remainders its size in bits can leave modulo 8: bit n set for remainder n.
    pub(super) remainders: u8,
    /// Runs to the end of the region around it: nothing in it says where it ends.
    pub(super) open: bool,
    /// Can be 0 bits long.
    pub(super) empty: bool,
    /// Holds a `@length_of(rest)`, which gives the end of the message.
    pub(super) rest: bool,
    /// Holds a type with a mistake: nothing is concluded from it.
    pub(super) unsound: bool,
}

pub(super) const NOTHING: Shape = Shape {
    size: Size::Fixed(0),
    remainders: 1,
    open: false,
    empty: true,
    rest: false,
    unsound: false,
};

pub(super) const PENDING: Shape = Shape {
    size: Size::Pending,
    remainders: 0,
    empty: false,
    ..NOTHING
};

impl Shape {
    pub(super) fn fixed(bits: u64) -> Shape {
        Shape {
            size: Size::Fixed(bits),
            remainders: 1u8
                .checked_shl(u32::try_from(bits % 8).unwrap_or(0))
                .unwrap_or(1),
            empty: bits == 0,
            ..NOTHING
        }
    }

    /// This, then `next`.
    pub(super) fn then(self, next: Shape) -> Shape {
        let size = match (self.size, next.size) {
            (Size::Pending, _) | (_, Size::Pending) => Size::Pending,
            (Size::Fixed(a), Size::Fixed(b)) => Size::Fixed(a.saturating_add(b)),
            _ => Size::Varies,
        };
        let mut remainders = 0u8;
        for shift in (0..8u32).filter(|n| next.remainders >> n & 1 == 1) {
            remainders |= self.remainders.rotate_left(shift);
        }
        Shape {
            size,
            remainders,
            open: self.open || next.open,
            empty: self.empty && next.empty,
            rest: self.rest || next.rest,
            unsound: self.unsound || next.unsound,
        }
    }

    /// Either this or `other`.
    pub(super) fn or(self, other: Shape) -> Shape {
        let size = match (self.size, other.size) {
            (Size::Pending, known) | (known, Size::Pending) => known,
            (a, b) if a == b => a,
            _ => Size::Varies,
        };
        Shape {
            size,
            remainders: self.remainders | other.remainders,
            open: self.open || other.open,
            empty: self.empty || other.empty,
            rest: self.rest || other.rest,
            unsound: self.unsound || other.unsound,
        }
    }

    /// Any number of these in a row.
    pub(super) fn repeated(self) -> Shape {
        let mut all = NOTHING;
        for _ in 0..8 {
            all = all.or(all.then(self));
        }
        Shape {
            size: Size::Varies,
            ..all
        }
    }

    /// `count` of these.
    pub(super) fn times(self, count: u64) -> Shape {
        // Remainders repeat after 8 steps; the size is multiplied.
        let mut some = NOTHING;
        for _ in 0..count % 8 {
            some = some.then(self);
        }
        let eight = (0..8).fold(NOTHING, |all, _| all.then(self));
        for _ in 0..(count / 8).min(8) {
            some = some.then(eight);
        }
        let size = match self.size {
            Size::Fixed(bits) => Size::Fixed(bits.saturating_mul(count)),
            other => other,
        };
        Shape { size, ..some }
    }

    /// The same, with its extent given by a length in bytes.
    pub(super) fn measured(self) -> Shape {
        if self.open && self.remainders != 0 {
            // It fills the length, which is whole bytes.
            return Shape {
                remainders: 1,
                open: false,
                ..self
            };
        }
        Shape {
            open: false,
            ..self
        }
    }

    /// Whether it is a whole number of bytes. What runs to the end of a region of whole bytes only has to be able
    /// to be.
    pub(super) fn whole(self) -> bool {
        self.unsound
            || self.remainders == 0
            || self.remainders == 1
            || (self.open && self.remainders & 1 == 1)
    }
}
