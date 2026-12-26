// Copyright (c) 2026 the Sarita project authors

//! Integers and checksums against a reference that works bit by bit (`common/naive.rs`), and the reference against
//! values from outside this repository.

#[path = "common/naive.rs"]
mod naive;

use naive::{ORDERS, checksum, legal, number, pack, read, unpack};
use sarita_arena_wire::codec::{decode, encode};
use sarita_arena_wire::parse;
use serde_json::json;

fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(0x5851_f42d_4c95_7f2d)
        .wrapping_add(0x1405_7b7e_f767_814f);
    state.rotate_left(32)
}

/// Patterns that tell bits and bytes apart, the extremes, each single bit, and a few others.
fn samples(width: u32, state: &mut u64) -> Vec<u64> {
    let all = u64::MAX >> (64 - width);
    let top = 1 << (width - 1);
    let mut samples = vec![0, 1, all, top, top - 1, 0x0123_4567_89ab_cdef & all];
    samples.extend((0..width).map(|n| 1 << n));
    samples.extend((0..4).map(|_| next(state) & all));
    samples
}

/// The value of a raw integer, by the definition of two's complement.
fn signed(raw: u64, width: u32) -> i64 {
    let top = if (raw >> (width - 1)) % 2 == 1 {
        1i128 << width
    } else {
        0
    };
    i64::try_from(i128::from(raw) - top).expect("64 bits")
}

#[test]
fn the_reference_agrees_with_layouts_worked_out_elsewhere() {
    // 0x1234 in the order of a network, and in the order of an x86 processor.
    for bits in ["msb_first", "lsb_first"] {
        assert_eq!(pack(&number(0x1234, 16, "big", bits), bits), [0x12, 0x34]);
        assert_eq!(
            pack(&number(0x1234, 16, "little", bits), bits),
            [0x34, 0x12]
        );
    }
    // The first four bytes of an IPv4 header: version 4, header length 5, service 0, total length 0x0054.
    let header = [
        number(4, 4, "big", "msb_first"),
        number(5, 4, "big", "msb_first"),
        number(0, 8, "big", "msb_first"),
        number(0x54, 16, "big", "msb_first"),
    ];
    assert_eq!(pack(&header.concat(), "msb_first"), [0x45, 0, 0, 0x54]);
    // C bit fields on little-endian machines (`unsigned a: 3, b: 10, c: 3`) are a | b << 3 | c << 13.
    let word = 5u16 | 0x2a7 << 3 | 6 << 13;
    let fields = [
        number(5, 3, "little", "lsb_first"),
        number(0x2a7, 10, "little", "lsb_first"),
        number(6, 3, "little", "lsb_first"),
    ];
    assert_eq!(pack(&fields.concat(), "lsb_first"), word.to_le_bytes());
}

#[test]
fn integers_of_every_width_at_every_bit() {
    let mut state = 1;
    let mut compared = 0;
    for (endian, bits) in ORDERS {
        for own in ["big", "little"] {
            for width in (1..=64u32).filter(|w| legal(endian, bits, *w)) {
                // An order of its own needs whole bytes, two or more.
                if own != endian && (width < 16 || !width.is_multiple_of(8)) {
                    continue;
                }
                let order = if own == endian {
                    String::new()
                } else {
                    format!(" @endian({own})")
                };
                for offset in 0..8u32 {
                    let before = if offset == 0 {
                        String::new()
                    } else {
                        format!("p: u{offset}, ")
                    };
                    let after = match (8 - (offset + width) % 8) % 8 {
                        0 => String::new(),
                        rest => format!(", q: u{rest}"),
                    };
                    let text = format!(
                        "protocol \"p\" {{ endian: {endian}; bits: {bits}; transport: udp; message: U; }}
                         message U {{ {before}x: u{width}{order}{after} }}
                         message I {{ {before}x: i{width}{order}{after} }}"
                    );
                    let p = parse("t.awire", &text).unwrap_or_else(|e| panic!("{text}\n{e}"));
                    for raw in samples(width, &mut state) {
                        // What is around the integer is all ones, so that a bit written too far shows.
                        let around = (1u64 << offset) - 1;
                        let rest = (8 - (offset + width) % 8) % 8;
                        let mut message = number(around, offset, endian, bits);
                        message.extend(number(raw, width, own, bits));
                        message.extend(number((1 << rest) - 1, rest, endian, bits));
                        let expected = pack(&message, bits);
                        for (ty, x) in [("U", json!(raw)), ("I", json!(signed(raw, width)))] {
                            let mut value = json!({ "x": x });
                            if offset > 0 {
                                value["p"] = json!(around);
                            }
                            if rest > 0 {
                                value["q"] = json!((1 << rest) - 1);
                            }
                            let what =
                                format!("{endian} {bits} {own} {ty}{width} at {offset}: {x}");
                            assert_eq!(encode(&p, ty, &value).as_ref(), Ok(&expected), "{what}");
                            let decoded = decode(&p, ty, &expected).expect(&what);
                            assert_eq!(decoded.value, value, "{what}");
                            compared += 1;
                        }
                        // The reference's own reader, from its own bytes.
                        let from = offset as usize;
                        let again = &unpack(&expected, bits)[from..from + width as usize];
                        assert_eq!(read(again, own, bits), raw);
                    }
                }
            }
        }
    }
    println!("{compared} integers");
    assert!(compared > 100_000, "{compared}");
}

/// Each algorithm: its bits, the "check" value (of `123456789`), and the values of nothing and of one byte `a`.
/// The check values are those of the CRC RevEng catalogue for the named algorithm: CRC-16/MODBUS 0x4b37,
/// CRC-16/IBM-3740 (known as CCITT-FALSE) 0x29b1, CRC-16/XMODEM 0x31c3, CRC-32/ISO-HDLC 0xcbf43926,
/// CRC-32/ISCSI (known as CRC-32C) 0xe3069283. The two others are plain arithmetic: 0x31 + … + 0x39 = 0x1dd, and
/// 0x31 ^ … ^ 0x39 = 0x31. Of nothing, a CRC is its start value combined with its last value. The values
/// of the one byte `a` were worked out with a separate program (Python, a register shifted left).
const CHECKS: [(&str, u32, u64, u64, u64); 7] = [
    ("crc16_modbus", 16, 0x4b37, 0xffff, 0xa87e),
    ("crc16_ccitt_false", 16, 0x29b1, 0xffff, 0x9d77),
    ("crc16_xmodem", 16, 0x31c3, 0, 0x7c87),
    ("crc32", 32, 0xcbf4_3926, 0, 0xe8b7_be43),
    ("crc32c", 32, 0xe306_9283, 0, 0xc1d0_4330),
    ("sum8", 8, 0xdd, 0, 0x61),
    ("xor8", 8, 0x31, 0, 0x61),
];

#[test]
fn checksums_have_their_published_check_values() {
    let mut state = 7;
    for (name, bits, check, nothing, one) in CHECKS {
        let text = format!(
            "protocol \"p\" {{ endian: big; bits: msb_first; transport: udp; message: M; }}
             message M {{ data: bytes, sum: u{bits} @checksum({name}, of: data) }}"
        );
        let p = parse("t.awire", &text).unwrap_or_else(|e| panic!("{e}"));
        let of = |data: &[u8]| {
            let digits: String = data.iter().map(|b| format!("{b:02x}")).collect();
            let bytes = encode(&p, "M", &json!({ "data": digits })).expect(name);
            decode(&p, "M", &bytes).expect(name);
            assert_eq!(&bytes[..data.len()], data);
            bytes[data.len()..]
                .iter()
                .fold(0u64, |sum, b| sum << 8 | u64::from(*b))
        };
        assert_eq!(of(b"123456789"), check, "{name}: the check value");
        assert_eq!(of(b""), nothing, "{name} of nothing");
        assert_eq!(of(b"a"), one, "{name} of one byte");
        assert_eq!(checksum(name, b"123456789"), check, "{name}: the reference");
        for length in 0..40 {
            let data: Vec<u8> = (0..length).map(|_| next(&mut state) as u8).collect();
            assert_eq!(of(&data), checksum(name, &data), "{name} of {data:02x?}");
        }
    }
}
