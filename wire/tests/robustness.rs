// Copyright (c) 2026 the Sarita project authors

//! Any text at all is either a valid description or a list of positioned mistakes: no panic, no hang.

use std::path::PathBuf;

use sarita_arena_wire::{Failure, limits, parse};

/// A small deterministic generator (xorshift64*).
struct Random(u64);

impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let value = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33;
        usize::try_from(value).unwrap_or(0) % below.max(1)
    }
}

const PIECES: [&str; 62] = [
    "protocol",
    "struct",
    "message",
    "chain",
    "encoding",
    "import",
    "part",
    "presence",
    "match",
    "enum",
    "u8",
    "i24",
    "u65",
    "bool",
    "f32",
    "bytes",
    "text",
    "M",
    "A",
    "a",
    "b",
    "`x y`",
    "`",
    "\"s\"",
    "\"",
    "'c'",
    "'",
    "0",
    "1",
    "7",
    "8",
    "0xFF",
    "340282366920938463463374607431768211456",
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    ",",
    ";",
    ":",
    "=",
    "=>",
    "..",
    "..=",
    "@",
    "@scale",
    "@length_of(self)",
    "@length_of(rest)",
    "@count_of(a)",
    "+",
    "-",
    "*",
    "/",
    "^",
    "_",
    "// c\n",
    "/// d\n",
    "/*",
    "é",
    "\n",
];

/// Whether the text is valid; asserts that every mistake has a place in it.
fn checked(text: &str) -> bool {
    match parse("t.awire", text) {
        Ok(protocol) => {
            assert!(protocol.to_json().is_object());
            true
        }
        Err(Failure::Invalid { errors, .. }) => {
            assert!(!errors.is_empty() && errors.len() <= limits::ERRORS);
            let lines: Vec<&str> = text.split('\n').collect();
            for error in &errors {
                assert_eq!(error.file, "t.awire");
                assert!(error.line >= 1 && error.column >= 1);
                let line = lines.get(error.line - 1).expect("a line of the text");
                assert!(error.column <= line.chars().count() + 1, "{error}\n{text}");
                assert_eq!(error.caret().lines().count(), 2, "{error}");
            }
            false
        }
        Err(other) => panic!("{other}"),
    }
}

fn packs() -> Vec<String> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../Protocols");
    ["modbus-tcp", "report-stream"]
        .iter()
        .map(|name| {
            std::fs::read_to_string(folder.join(name).join("protocol.awire")).expect("a pack")
        })
        .collect()
}

#[test]
fn random_pieces_of_the_language_never_panic() {
    let mut random = Random(0x5EED);
    for _ in 0..6000 {
        let count = random.next(60);
        let pieces: Vec<&str> = (0..count)
            .map(|_| PIECES[random.next(PIECES.len())])
            .collect();
        checked(&pieces.join([" ", ""][random.next(2)]));
    }
}

#[test]
fn random_characters_never_panic() {
    let mut random = Random(7);
    for _ in 0..3000 {
        let count = random.next(80);
        let text: String = (0..count)
            .filter_map(|_| {
                let most = [0x80, 0x300, 0x11_0000][random.next(3)];
                char::from_u32(u32::try_from(random.next(most)).ok()?)
            })
            .collect();
        checked(&text);
    }
}

#[test]
fn mangled_worked_examples_never_panic() {
    let packs = packs();
    let mut random = Random(99);
    let mut valid = 0;
    for round in 0..4000 {
        let mut chars: Vec<char> = packs[round % 2].chars().collect();
        for _ in 0..=random.next(3) {
            let at = random.next(chars.len());
            match random.next(4) {
                0 => {
                    chars.remove(at);
                }
                1 => {
                    let to = (at + random.next(40)).min(chars.len());
                    chars.drain(at..to);
                }
                2 => chars.truncate(at.max(1)),
                _ => {
                    let piece = PIECES[random.next(PIECES.len())];
                    chars.splice(at..at, piece.chars());
                }
            }
        }
        valid += usize::from(checked(&chars.into_iter().collect::<String>()));
    }
    // Some changes only touch a comment; most do not.
    assert!(valid > 0 && valid < 3000, "{valid} valid");
}

#[test]
fn every_prefix_of_a_worked_example_is_an_error_with_a_place() {
    for pack in packs() {
        for (end, _) in pack.char_indices().step_by(3) {
            checked(&pack[..end]);
        }
    }
}

#[test]
fn large_and_deep_descriptions_end_quickly() {
    let block = "protocol \"p\" { endian: big; bits: msb_first; transport: udp; message: M; }\n";
    let chained: String = (0..1999)
        .map(|i| format!("struct S{i} {{ a: S{} }}\n", i + 1))
        .collect();
    let ended = chained.replace("a: S1999", "a: u8");
    assert!(checked(&format!("{block}message M {{ a: S0 }}\n{ended}")));
    let cycle = chained.replace("a: S1999", "a: S0");
    checked(&format!("{block}message M {{ a: S0 }}\n{cycle}"));
    let doubled: String = (0..60)
        .map(|i| format!("struct D{i} {{ a: D{0}, b: D{0} }}\n", i + 1))
        .collect();
    checked(&format!(
        "{block}message M {{ a: D0 }}\n{doubled}struct D60 {{ x: u8 }}"
    ));
    checked(&format!(
        "{block}message M {{ a: {}u8{} }}",
        "[".repeat(100_000),
        "]".repeat(100_000)
    ));
    checked(&format!(
        "{block}message M {{ a: u8 = {}1 }}",
        "-".repeat(100_000)
    ));
    checked(&"{(".repeat(200_000));
    let fields: String = (0..60_000).map(|i| format!("f{i}:u65,")).collect();
    checked(&format!("{block}message M {{ {fields} }}"));
    checked(&" ".repeat(limits::FILE_BYTES + 1));
}
