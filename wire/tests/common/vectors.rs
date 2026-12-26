// Copyright (c) 2026 the Sarita project authors

//! Reads the conformance set (`tests/conformance`, whose README says what the files look like), and what every message
//! must hold to, right or wrong.
#![allow(dead_code)] // each test file uses some of them

use std::path::{Path, PathBuf};

use sarita_arena_wire::codec::{DecodeReason, EncodeReason, decode, encode};
use sarita_arena_wire::{Protocol, load};
use serde_json::Value;

/// One vector: its fields in the order written.
pub struct Vector {
    /// Where it is, for messages.
    pub place: String,
    fields: Vec<(String, String)>,
}

impl Vector {
    pub fn all(&self, key: &str) -> Vec<&str> {
        let same = self.fields.iter().filter(|(k, _)| k == key);
        same.map(|(_, v)| v.as_str()).collect()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.all(key).first().copied()
    }

    pub fn need(&self, key: &str) -> &str {
        let missing = || panic!("{}: no `{key}`", self.place);
        self.get(key).unwrap_or_else(missing)
    }

    pub fn bytes(&self) -> Vec<u8> {
        let digits: String = self.need("bytes").split_whitespace().collect();
        let pair = |at| u8::from_str_radix(&digits[at..at + 2], 16);
        let bytes: Result<_, _> = (0..digits.len()).step_by(2).map(pair).collect();
        bytes.unwrap_or_else(|e| panic!("{}: {e}", self.place))
    }

    pub fn value(&self) -> Value {
        serde_json::from_str(self.need("value")).unwrap_or_else(|e| panic!("{}: {e}", self.place))
    }

    /// Whether its bytes are a message without a mistake.
    pub fn is_valid_message(&self) -> bool {
        self.get("vector").is_some() && self.need("way") != "encode"
    }
}

const KEYS: [&str; 12] = [
    "vector", "fail", "type", "way", "bytes", "value", "message", "as", "note", "path", "at",
    "reason",
];

fn read(file: &Path) -> Vec<Vector> {
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let mut vectors: Vec<Vector> = Vec::new();
    for (at, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let place = format!("{}:{}", file.display(), at + 1);
        let Some((key, value)) = line.split_once(':') else {
            panic!("{place}: no `key: value`");
        };
        assert!(KEYS.contains(&key), "{place}: unknown key `{key}`");
        if key == "vector" || key == "fail" {
            vectors.push(Vector {
                place: format!("{place} ({})", value.trim()),
                fields: Vec::new(),
            });
        }
        let vector = vectors
            .last_mut()
            .unwrap_or_else(|| panic!("{place}: before a vector"));
        vector
            .fields
            .push((key.to_owned(), value.trim().to_owned()));
    }
    assert!(!vectors.is_empty(), "{}: no vectors", file.display());
    vectors
}

/// Every folder of the conformance set: its description and its vectors.
pub fn conformance() -> Vec<(Protocol, Vec<Vector>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance");
    let entries = std::fs::read_dir(&root).expect("the conformance set");
    let mut folders: Vec<PathBuf> = entries.map(|e| e.expect("an entry").path()).collect();
    folders.retain(|path| path.is_dir());
    folders.sort();
    let one = |folder: &PathBuf| {
        let protocol = load(&folder.join("format.awire")).unwrap_or_else(|e| panic!("{e}"));
        (protocol, read(&folder.join("vectors.txt")))
    };
    folders.iter().map(one).collect()
}

/// The word of the README for a mistake in a message.
pub fn decode_kind(reason: &DecodeReason) -> &'static str {
    match reason {
        DecodeReason::RanOut { .. } => "ran_out",
        DecodeReason::Constant { .. } => "constant",
        DecodeReason::Length { .. } => "length",
        DecodeReason::Count { .. } => "count",
        DecodeReason::Checksum { .. } => "checksum",
        DecodeReason::NoArm(_) => "no_arm",
        DecodeReason::OutOfRange(_) => "out_of_range",
        DecodeReason::Trailing(_) => "trailing",
        DecodeReason::NotWhole => "not_whole",
        DecodeReason::TooLarge(_) => "too_large",
        _ => "another",
    }
}

/// The word of the README for a value that cannot be written.
pub fn encode_kind(reason: &EncodeReason) -> &'static str {
    match reason {
        EncodeReason::Missing => "missing",
        EncodeReason::Selector(_) => "selector",
        EncodeReason::NoSuchField => "no_such_field",
        EncodeReason::NoSuchMessage { .. } => "no_such_message",
        EncodeReason::NoArm(_) => "no_arm",
        EncodeReason::WrongKind { .. } => "wrong_kind",
        EncodeReason::DoesNotFit { .. } | EncodeReason::ScaledDoesNotFit(_) => "does_not_fit",
        EncodeReason::Digits { .. } => "digits",
        EncodeReason::UnknownName(_) => "unknown_name",
        EncodeReason::WrongSize { .. } => "wrong_size",
        EncodeReason::Constant(_) => "constant",
        EncodeReason::Malformed(_) => "malformed",
        EncodeReason::NotWhole => "not_whole",
        EncodeReason::TooLarge(_) => "too_large",
        _ => "another",
    }
}

/// What came of a message in [`holds`].
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Refused,
    Exact,
    Noted,
}

/// What any bytes at all must hold to: a mistake with a place inside them, or a value that encodes back to exactly them
/// (also after it has been written as JSON text), or one with a note, which then does not. `Err` says what is wrong.
pub fn holds(protocol: &Protocol, ty: &str, bytes: &[u8]) -> Result<Outcome, String> {
    let shown = format!("{ty} {bytes:02x?}");
    let decoded = match decode(protocol, ty, bytes) {
        Ok(decoded) => decoded,
        Err(error) => {
            if error.byte * 8 + error.bit > bytes.len() * 8 || error.bit > 7 {
                return Err(format!("{shown}: a place outside: {error}"));
            }
            return Ok(Outcome::Refused);
        }
    };
    let text = decoded.value.to_string();
    let again: Value = serde_json::from_str(&text).map_err(|e| format!("{shown}: {e}"))?;
    if again != decoded.value {
        return Err(format!("{shown}: as text it is another value: {text}"));
    }
    match (encode(protocol, ty, &again), decoded.notes.is_empty()) {
        (Ok(back), true) if back == bytes => Ok(Outcome::Exact),
        (Ok(back), true) => Err(format!("{shown}: {text} encodes to {back:02x?}, no note")),
        (Err(error), true) => Err(format!("{shown}: {text} does not encode: {error}")),
        (Ok(back), false) if back == bytes => {
            Err(format!("{shown}: exact in spite of {:?}", decoded.notes))
        }
        (_, false) => Ok(Outcome::Noted),
    }
}
