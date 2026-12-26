// Copyright (c) 2026 the Sarita project authors

//! Where bytes do not come back exactly, by design: each case has a note that says so, and what is written instead. And the
//! limits of size and number.

mod common;

use common::{field, valid};
use sarita_arena_wire::Protocol;
use sarita_arena_wire::codec::{decode, encode};
use serde_json::{Value, json};

/// The message decodes with exactly these notes, and its value encodes to `back`.
fn noted(p: &Protocol, bytes: &[u8], notes: &[&str], back: &[u8]) -> Value {
    let decoded = decode(p, "M", bytes).unwrap_or_else(|e| panic!("{bytes:02x?}: {e}"));
    let found: Vec<String> = decoded.notes.iter().map(ToString::to_string).collect();
    assert_eq!(found, notes, "{bytes:02x?}");
    assert_eq!(encode(p, "M", &decoded.value).as_deref(), Ok(back));
    decoded.value
}

#[test]
fn spares_come_back_as_zeros() {
    let p = valid("message M { a: u4, _: u4, _: bytes(2) }");
    noted(&p, &[0x50, 0, 0], &[], &[0x50, 0, 0]);
    noted(
        &p,
        &[0x57, 0, 1],
        &[
            "`_`: byte 0, bit 4: a spare is not zero: 7",
            "`_`: byte 1, bit 0: a spare is not zero: \"0001\"",
        ],
        &[0x50, 0, 0],
    );
}

#[test]
fn a_presence_map_comes_back_as_short_as_it_can_be() {
    let p = valid("message M { presence(bits: 7, extended) { 1 => a: u8, 8 => b: u8 } }");
    noted(
        &p,
        &[0x81, 0x01, 0x00, 9],
        &["byte 2, bit 0: the presence map is longer than needed"],
        &[0x80, 9],
    );
    // An empty byte before one that is needed is needed too.
    noted(&p, &[0x01, 0x80, 9], &[], &[0x01, 0x80, 9]);
}

#[test]
fn a_chain_comes_back_up_to_the_last_part_of_which_a_field_is_given() {
    let p = valid(
        "message M { c: C } chain C { part { a: u7 } part { _: u7 } part { b: u7 } part { _: u7 } }",
    );
    // Zeros that were there are given, so they stay.
    noted(&p, &[0x01, 0x01, 0x00], &[], &[0x01, 0x01, 0x00]);
    let end = |byte: usize| {
        format!("`c`: byte {byte}, bit 0: a part without a value of its own ends the chain")
    };
    noted(&p, &[0x03, 0x00], &[&end(1)], &[0x02]);
    noted(
        &p,
        &[0x03, 0x01, 0x05, 0x00],
        &[&end(3)],
        &[0x03, 0x01, 0x04],
    );
}

#[test]
fn a_scaled_value_near_53_bits_may_not_tell_its_raw_value() {
    let p = valid("message M { x: u53 @scale(1 / 3) @offset(1000000), _: u3 }");
    // The f64 numbers from 2^51 on are halves, the values of neighbouring raw values a third apart. Raw 2^53 - 4 is
    // 3002399752580329 1/3 and 2^53 - 3 is 3002399752580329 2/3; the nearest half of both is 3002399752580329.5.
    let all = [0xff; 6];
    let message = |last: u8| [&all[..], &[last]].concat();
    let (one, other) = (message(0xe8), message(0xe0));
    let values = [&one, &other].map(|bytes| decode(&p, "M", bytes).unwrap());
    assert_eq!(values[0].value, values[1].value);
    let notes: Vec<usize> = values.iter().map(|d| d.notes.len()).collect();
    assert_eq!(
        notes.iter().sum::<usize>(),
        1,
        "one of the two comes back: {notes:?}"
    );
    // Of 2^53 - 1 and 2^53, which have the same value, the second is chosen, and no u53 holds it.
    let last = decode(&p, "M", &message(0xf8)).unwrap();
    assert_eq!(last.notes.len(), 1);
    let error = encode(&p, "M", &last.value).unwrap_err().to_string();
    assert_eq!(
        error,
        "`x`: 3002399752580330.5 needs the raw value 9007199254740992 (scale 1/3, offset 1000000), which does not fit \
         u53; the field holds 1000000 to 9007199257740991/3"
    );
    // Up to 2^51 in value there is no note: tried around powers of two.
    for shift in 1..=52 {
        for near in -2..=2i64 {
            let raw = ((1i64 << shift) + near).max(0) as u64;
            let bytes = (raw << 3).to_be_bytes();
            noted(&p, &bytes[1..], &[], &bytes[1..]);
        }
    }
}

#[test]
fn floats_survive_being_written_as_text() {
    let p = valid("message M { x: f64, y: f32 }");
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..20_000 {
        state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(11);
        let mut bytes = (state ^ (state >> 29)).to_be_bytes().to_vec();
        bytes.extend(&(state >> 17).to_be_bytes()[4..]);
        let text = decode(&p, "M", &bytes).unwrap().value.to_string();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(encode(&p, "M", &value).as_ref(), Ok(&bytes), "{text}");
    }
}

#[test]
fn many_checksums_are_written_in_a_moment() {
    let p = valid(
        "message M { rows: [Row], all: u32 @checksum(crc32, of: rows) } struct Row { a: u8, c: u8 @checksum(xor8, of: a) }",
    );
    let rows: Vec<Value> = (0..200_000).map(|n| json!({ "a": n % 256 })).collect();
    let started = std::time::Instant::now();
    let bytes = encode(&p, "M", &json!({ "rows": rows })).unwrap();
    decode(&p, "M", &bytes).unwrap();
    // Comparing each with every other would take minutes.
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
}

#[test]
fn the_same_description_is_judged_the_same_every_time() {
    // Two lengths around one open field; which of them was looked at first used to be a matter of chance.
    for _ in 0..50 {
        let p = valid(
            "message M { all: u8 @length_of(a..d), some: u8 @length_of(b..c), a: u8, b: bytes, c: u8, d: [u8] }",
        );
        field(&p, "M", "d");
    }
}
