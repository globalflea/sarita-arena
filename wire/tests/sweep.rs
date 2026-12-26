// Copyright (c) 2026 the Sarita project authors

//! Every valid message of the conformance set and of the two packs, cut at every byte and with every single bit turned:
//! a mistake with a place, or a value that is exactly those bytes, or a note that says why it is not.

mod common;
#[path = "common/vectors.rs"]
mod vectors;

use std::path::Path;

use sarita_arena_wire::codec::{DecodeReason, decode};
use sarita_arena_wire::{Protocol, load};
use vectors::{Outcome, conformance, holds};

/// How many came out each way.
#[derive(Default, Debug)]
struct Tally {
    refused: usize,
    exact: usize,
    noted: usize,
    wrong: Vec<String>,
}

impl Tally {
    fn one(&mut self, protocol: &Protocol, ty: &str, bytes: &[u8]) {
        match holds(protocol, ty, bytes) {
            Ok(Outcome::Refused) => self.refused += 1,
            Ok(Outcome::Exact) => self.exact += 1,
            Ok(Outcome::Noted) => self.noted += 1,
            Err(text) => self.wrong.push(text),
        }
    }

    /// The message itself, every beginning of it, one byte more, and each bit turned.
    fn sweep(&mut self, protocol: &Protocol, ty: &str, bytes: &[u8]) {
        for length in 0..=bytes.len() {
            self.one(protocol, ty, &bytes[..length]);
        }
        self.one(protocol, ty, &[bytes, &[0]].concat());
        for bit in 0..bytes.len() * 8 {
            let mut turned = bytes.to_vec();
            turned[bit / 8] ^= 1 << (bit % 8);
            self.one(protocol, ty, &turned);
        }
    }

    fn done(self, at_least: usize) {
        let Tally {
            refused,
            exact,
            noted,
            wrong,
        } = self;
        println!("{refused} refused, {exact} exact, {noted} with a note");
        assert!(
            wrong.is_empty(),
            "{} wrong:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
        assert!(refused + exact + noted >= at_least);
        assert!(refused > 0 && exact > 0);
    }
}

#[test]
fn the_conformance_set_cut_and_turned() {
    let mut tally = Tally::default();
    for (protocol, vectors) in conformance() {
        for vector in vectors.iter().filter(|v| v.is_valid_message()) {
            tally.sweep(&protocol, vector.need("type"), &vector.bytes());
        }
    }
    tally.done(3000);
}

/// The messages of the two packs, as in `codec_messages.rs` and more.
fn packs() -> Vec<(Protocol, &'static str, Vec<u8>)> {
    let pack = |name: &str| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Protocols");
        load(&root.join(name).join("protocol.awire")).unwrap_or_else(|e| panic!("{e}"))
    };
    let frame = |tail: &[u8]| [&[1, 2, 0, 0, 0, tail.len() as u8 + 1, 17][..], tail].concat();
    let mut all = Vec::new();
    for (ty, tail) in [
        ("Request", &[3, 0, 100, 0, 2][..]),
        ("Request", &[6, 0, 1, 0xab, 0xcd]),
        ("Request", &[0x2b, 14, 1]),
        ("Response", &[3, 4, 0, 7, 2, 1]),
        ("Response", &[6, 0, 1, 0, 3]),
        ("Response", &[0x83, 2]),
        ("Response", &[0x2b]),
    ] {
        all.push((pack("modbus-tcp"), ty, frame(tail)));
    }
    let records = [
        &[
            0b1111_1111,
            0b1000_0000,
            1,
            2,
            0x40,
            0,
            0,
            0xc0,
            0,
            0,
            0x31,
            0xa0,
        ][..],
        &[2, 0, 128, 0xff, 0x80, 0, 0, 0, 1, 0xc0, 5, 1, 0, 0x0a, 0x7f],
        &[0x04, 0x20, 0xf1, 0xcb, 0x38, 0x20, 3, 0xaa, 0xbb],
        &[
            0x80, 3, 4, 0x20, 0, 0x20, 1, 0, 0x10, 0, 0x40, 0, 0, 0, 0, 0, 1,
        ],
    ]
    .concat();
    let block = [&[48, 0, records.len() as u8 + 3][..], &records].concat();
    all.push((pack("report-stream"), "Block", block));
    all
}

#[test]
fn the_packs_cut_and_turned() {
    let mut tally = Tally::default();
    for (protocol, ty, bytes) in packs() {
        let decoded = decode(&protocol, ty, &bytes).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(decoded.notes, []);
        tally.sweep(&protocol, ty, &bytes);
    }
    tally.done(1000);
}

#[test]
fn every_mistake_names_its_field() {
    // Only a presence map, a chain's own bits and the end of the message have no field to name.
    for (protocol, vectors) in conformance() {
        let nameless = ["presence", "records", "choice_in"];
        let nameless = nameless
            .iter()
            .any(|start| protocol.name.starts_with(start));
        for vector in vectors.iter().filter(|v| v.is_valid_message()) {
            let bytes = vector.bytes();
            for length in 0..bytes.len() {
                let Err(error) = decode(&protocol, vector.need("type"), &bytes[..length]) else {
                    continue;
                };
                let end = matches!(
                    error.reason,
                    DecodeReason::Trailing(_) | DecodeReason::NotWhole
                );
                assert!(
                    !error.path.is_empty() || nameless || end,
                    "{}: {error}",
                    vector.place
                );
            }
        }
    }
}
