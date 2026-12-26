// Copyright (c) 2026 the Sarita project authors

//! The checksum algorithms.

use crate::model::Algorithm;

/// The checksum of `bytes`; `None` for an algorithm that the model does not list.
pub(super) fn checksum(algorithm: Algorithm, bytes: &[u8]) -> Option<u64> {
    Some(match algorithm.name {
        "crc16_modbus" => reflected(0xa001, 0xffff, bytes).into(),
        "crc16_ccitt_false" => forward(0xffff, bytes).into(),
        "crc16_xmodem" => forward(0, bytes).into(),
        "crc32" => (!reflected(0xedb8_8320, u32::MAX, bytes)).into(),
        "crc32c" => (!reflected(0x82f6_3b78, u32::MAX, bytes)).into(),
        "sum8" => bytes.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)).into(),
        "xor8" => bytes.iter().fold(0u8, |sum, b| sum ^ b).into(),
        _ => return None,
    })
}

/// A CRC that takes the least significant bit first; `polynomial` is reversed.
fn reflected(polynomial: u32, start: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(start, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            if sum & 1 == 1 {
                (sum >> 1) ^ polynomial
            } else {
                sum >> 1
            }
        })
    })
}

/// A CRC of 16 bits by the polynomial 0x1021 that takes the most significant bit first.
fn forward(start: u16, bytes: &[u8]) -> u16 {
    bytes.iter().fold(start, |sum, byte| {
        (0..8).fold(sum ^ (u16::from(*byte) << 8), |sum, _| {
            if sum & 0x8000 == 0 {
                sum << 1
            } else {
                (sum << 1) ^ 0x1021
            }
        })
    })
}
