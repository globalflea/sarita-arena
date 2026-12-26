// Copyright (c) 2026 the Sarita project authors

//! Numbers at any bit of a run of bytes. Positions count bits from the start, in the order the fields are written.

use crate::model::{BitOrder, Endian};

/// Where the bits of a number go: the file's bit order and the number's byte order.
#[derive(Debug, Clone, Copy)]
pub(super) struct Order {
    pub(super) bits: BitOrder,
    pub(super) endian: Endian,
}

impl Order {
    /// The groups of bits of a number, most significant first: the offset and the width of each. Within a group the
    /// bit order alone says where each bit goes.
    fn groups(self, width: u32) -> impl Iterator<Item = (usize, u32)> {
        let along = match self.bits {
            BitOrder::MsbFirst => Endian::Big,
            BitOrder::LsbFirst => Endian::Little,
        };
        let whole = self.endian == along || width <= 8;
        let (count, size) = if whole { (1, width) } else { (width / 8, 8) };
        (0..count).map(move |index| {
            let byte = match self.endian {
                Endian::Big => index,
                Endian::Little => count - 1 - index,
            };
            (byte as usize * 8, size)
        })
    }
}

/// The byte and the mask of the bit at `position`.
fn place(order: BitOrder, position: usize) -> (usize, u8) {
    let bit = position % 8;
    let mask = match order {
        BitOrder::MsbFirst => 0x80 >> bit,
        BitOrder::LsbFirst => 1 << bit,
    };
    (position / 8, mask)
}

/// The position of the `index`th most significant bit of a group.
fn nth(order: BitOrder, start: usize, width: u32, index: u32) -> usize {
    match order {
        BitOrder::MsbFirst => start + index as usize,
        BitOrder::LsbFirst => start + (width - 1 - index) as usize,
    }
}

/// The number of `width` (at most 64) bits at `position`. Bits past the end read as 0; the caller checks the end.
pub(super) fn get(bytes: &[u8], order: Order, position: usize, width: u32) -> u64 {
    if width == 8 && position.is_multiple_of(8) {
        return bytes.get(position / 8).copied().unwrap_or(0).into();
    }
    let mut value = 0u64;
    for (offset, size) in order.groups(width) {
        for index in 0..size {
            let (byte, mask) = place(order.bits, nth(order.bits, position + offset, size, index));
            let set = bytes.get(byte).is_some_and(|b| b & mask != 0);
            value = (value << 1) | u64::from(set);
        }
    }
    value
}

/// Writes the low `width` (at most 64) bits of `value` at `position`, over zeros; grows `bytes` as needed.
pub(super) fn put(bytes: &mut Vec<u8>, order: Order, position: usize, width: u32, value: u64) {
    reach(bytes, position + width as usize);
    let mut left = width;
    for (offset, size) in order.groups(width) {
        for index in 0..size {
            left -= 1;
            let (byte, mask) = place(order.bits, nth(order.bits, position + offset, size, index));
            if (value >> left) & 1 == 1
                && let Some(byte) = bytes.get_mut(byte)
            {
                *byte |= mask;
            }
        }
    }
}

/// Makes `bytes` long enough for `bits` bits.
pub(super) fn reach(bytes: &mut Vec<u8>, bits: usize) {
    let length = bits.div_ceil(8);
    if bytes.len() < length {
        bytes.resize(length, 0);
    }
}

/// The bytes from one position to another, which need not start at a byte.
pub(super) fn octets(bytes: &[u8], order: Order, from: usize, to: usize) -> Vec<u8> {
    let starts = (from..to).step_by(8);
    starts.map(|at| get(bytes, order, at, 8) as u8).collect()
}

/// The order of the codes of a text: those that are not whole bytes run as the bits do.
pub(super) fn coding(order: Order, width: u32) -> Order {
    let along = match order.bits {
        BitOrder::MsbFirst => Endian::Big,
        BitOrder::LsbFirst => Endian::Little,
    };
    let endian = if width.is_multiple_of(8) {
        order.endian
    } else {
        along
    };
    Order { endian, ..order }
}
