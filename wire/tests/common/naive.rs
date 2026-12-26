// Copyright (c) 2026 the Sarita project authors

//! A reference that is slow and simple on purpose, sharing nothing with the
//! codec: numbers and checksums as lists of single bits. Bits are listed in the order of the message: the first is at
//! position 0, which is the top bit of the first byte with `msb_first` and its bottom bit with `lsb_first`.
#![allow(dead_code)] // each test file uses some of it

/// The four combinations of a file's settings, as written in a description.
pub const ORDERS: [(&str, &str); 4] = [
    ("big", "msb_first"),
    ("little", "msb_first"),
    ("big", "lsb_first"),
    ("little", "lsb_first"),
];

/// Whether a number of `width` bits has an order at all.
pub fn legal(endian: &str, bits: &str, width: u32) -> bool {
    width <= 8 || width.is_multiple_of(8) || (endian == "big") == (bits == "msb_first")
}

/// The bits of a number in the order of the message.
pub fn number(value: u64, width: u32, endian: &str, bits: &str) -> Vec<bool> {
    // As one writes it: the most significant bit first.
    let written: Vec<bool> = (0..width).rev().map(|n| (value >> n) % 2 == 1).collect();
    if width <= 8 || !width.is_multiple_of(8) {
        // Within one byte, or where bytes and bits run the same way, only the direction of the bits matters.
        return match bits {
            "msb_first" => written,
            _ => written.into_iter().rev().collect(),
        };
    }
    let mut bytes: Vec<Vec<bool>> = written.chunks(8).map(<[bool]>::to_vec).collect();
    if endian == "little" {
        bytes.reverse();
    }
    if bits == "lsb_first" {
        bytes.iter_mut().for_each(|byte| byte.reverse());
    }
    bytes.concat()
}

/// The number that these bits are.
pub fn read(message: &[bool], endian: &str, bits: &str) -> u64 {
    // The weight of each place is found by writing a number with that single bit.
    let width = message.len() as u32;
    let mut value = 0;
    for weight in 0..width {
        let place = number(1 << weight, width, endian, bits);
        let at = place.iter().position(|bit| *bit).expect("one bit");
        if message[at] {
            value += 1u64 << weight;
        }
    }
    value
}

/// Bits in the order of the message as bytes; what is missing in the last byte is 0.
pub fn pack(message: &[bool], bits: &str) -> Vec<u8> {
    let byte = |eight: &[bool]| {
        let mut value = 0u32;
        for (at, bit) in eight.iter().enumerate() {
            let weight = if bits == "msb_first" {
                [128, 64, 32, 16, 8, 4, 2, 1][at]
            } else {
                [1, 2, 4, 8, 16, 32, 64, 128][at]
            };
            value += if *bit { weight } else { 0 };
        }
        value as u8
    };
    message.chunks(8).map(byte).collect()
}

/// Bytes as bits in the order of the message.
pub fn unpack(bytes: &[u8], bits: &str) -> Vec<bool> {
    bytes
        .iter()
        .flat_map(|byte| number((*byte).into(), 8, "big", bits))
        .collect()
}

/// The parameters by which the CRCs are catalogued: width, polynomial, start, whether bytes go in and the result
/// comes out with the lowest bit first, and what the result is combined with at the end.
fn catalogued(name: &str) -> Option<(usize, u64, u64, bool, u64)> {
    Some(match name {
        "crc16_modbus" => (16, 0x8005, 0xffff, true, 0),
        "crc16_ccitt_false" => (16, 0x1021, 0xffff, false, 0),
        "crc16_xmodem" => (16, 0x1021, 0, false, 0),
        "crc32" => (32, 0x04c1_1db7, 0xffff_ffff, true, 0xffff_ffff),
        "crc32c" => (32, 0x1edc_6f41, 0xffff_ffff, true, 0xffff_ffff),
        _ => return None,
    })
}

/// A checksum: a CRC as the long division of a list of bits.
pub fn checksum(name: &str, bytes: &[u8]) -> u64 {
    match name {
        "sum8" => return bytes.iter().map(|b| u64::from(*b)).sum::<u64>() % 256,
        "xor8" => {
            let odd = |n: u32| bytes.iter().filter(|b| (**b >> n) % 2 == 1).count() % 2 == 1;
            return (0..8).filter(|n| odd(*n)).map(|n| 1u64 << n).sum();
        }
        _ => {}
    }
    let (width, polynomial, start, reflected, last) = catalogued(name).expect("a CRC");
    let written = |value: u64| -> Vec<bool> {
        let bits = (0..width).rev();
        bits.map(|n| (value >> n) % 2 == 1).collect()
    };
    let order = if reflected { "lsb_first" } else { "msb_first" };
    let mut dividend = unpack(bytes, order);
    dividend.extend(vec![false; width]);
    // The start value is combined with the first bits of the message with its zeros behind it.
    for (bit, start) in dividend.iter_mut().zip(written(start)) {
        *bit ^= start;
    }
    let divisor = written(polynomial);
    for at in 0..bytes.len() * 8 {
        if dividend[at] {
            for (n, bit) in divisor.iter().enumerate() {
                dividend[at + 1 + n] ^= bit;
            }
        }
    }
    let mut rest = dividend[bytes.len() * 8..].to_vec();
    if reflected {
        rest.reverse();
    }
    rest.iter()
        .fold(0, |value, bit| value * 2 + u64::from(*bit))
        ^ last
}
