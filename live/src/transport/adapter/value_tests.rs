// Copyright (c) 2026 the Sarita project authors

//! Round trips of values through the wire form: random values (a fixed-seed generator, many cases) and the edges.

use std::collections::BTreeMap;

use prost::Message;
use sarita_arena::value::Value;

use super::*;

/// splitmix64: a small deterministic generator for the property tests.
struct Draws(u64);

impl Draws {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn text(&mut self) -> String {
        let pool = [
            "",
            "a",
            "Plc3",
            "ünï",
            "日本",
            "\u{0}",
            "line\nbreak",
            "{\"x\":1}",
            "encoding",
            "data",
        ];
        let mut s = String::new();
        for _ in 0..self.below(3) {
            s.push_str(pool[self.below(pool.len() as u64) as usize]);
        }
        s
    }

    fn value(&mut self, depth: u32) -> Value {
        let kinds = if depth == 0 { 5 } else { 7 };
        match self.below(kinds) {
            0 => Value::Null,
            1 => Value::Boolean(self.below(2) == 1),
            2 => Value::Integer(match self.below(4) {
                0 => i64::MIN,
                1 => i64::MAX,
                2 => 0,
                _ => self.next() as i64,
            }),
            3 => {
                let r = f64::from_bits(self.next());
                Value::Real(if r.is_finite() {
                    r
                } else {
                    self.below(1000) as f64 + 0.5
                })
            }
            4 => Value::String(self.text()),
            5 => Value::Array((0..self.below(4)).map(|_| self.value(depth - 1)).collect()),
            _ => {
                let mut fields = BTreeMap::new();
                for _ in 0..self.below(4) {
                    fields.insert(self.text(), self.value(depth - 1));
                }
                Value::Object(fields)
            }
        }
    }
}

/// Encodes to bytes and decodes again, as the wire does.
fn through_the_wire(value: &Value, binary: bool) -> Value {
    let bytes = to_proto(value, binary).encode_to_vec();
    from_proto(proto::Value::decode(bytes.as_slice()).unwrap())
}

#[test]
fn random_values_survive_the_round_trip_exactly_with_integers_and_reals_kept_apart() {
    let mut draws = Draws(7);
    for case in 0..5_000 {
        let value = draws.value(4);
        for binary in [false, true] {
            let back = through_the_wire(&value, binary);
            assert_eq!(back, value, "case {case}");
            // `==` on values compares 1 and 1.0 as different types: the canonical text shows the kind kept.
            assert_eq!(back.canonical_json(), value.canonical_json(), "case {case}");
        }
    }
}

#[test]
fn an_integer_and_a_real_of_the_same_number_stay_different_kinds() {
    assert_eq!(
        through_the_wire(&Value::Integer(1), false),
        Value::Integer(1)
    );
    assert_eq!(through_the_wire(&Value::Real(1.0), false), Value::Real(1.0));
    assert!(matches!(
        to_proto(&Value::Integer(1), false).kind,
        Some(Kind::Integer(1))
    ));
    assert!(matches!(
        to_proto(&Value::Real(1.0), false).kind,
        Some(Kind::Real(_))
    ));
    let negative_zero = through_the_wire(&Value::Real(-0.0), false);
    assert!(matches!(negative_zero, Value::Real(r) if r == 0.0 && r.is_sign_negative()));
    assert!(
        matches!(through_the_wire(&Value::Real(f64::NAN), false), Value::Real(r) if r.is_nan())
    );
}

#[test]
fn random_bytes_become_the_base64_object_and_go_back_as_bytes_only_to_a_binary_adapter() {
    let mut draws = Draws(11);
    for _ in 0..2_000 {
        let bytes: Vec<u8> = (0..draws.below(64)).map(|_| draws.next() as u8).collect();
        let wire = proto::Value {
            kind: Some(Kind::Binary(bytes.clone())),
        };
        let object = from_proto(wire.clone());
        assert_eq!(object, binary_object(&bytes));
        assert_eq!(to_proto(&object, true), wire);
        assert!(matches!(
            to_proto(&object, false).kind,
            Some(Kind::Object(_))
        ));
    }
}

#[test]
fn objects_that_only_look_binary_stay_objects() {
    let object = |pairs: &[(&str, Value)]| {
        Value::Object(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        )
    };
    let text = |s: &str| Value::String(s.to_owned());
    for value in [
        object(&[("encoding", text("hex")), ("data", text("00"))]),
        object(&[("encoding", text("base64")), ("data", text("not base64!"))]),
        object(&[("encoding", text("base64")), ("data", Value::Integer(1))]),
        object(&[
            ("encoding", text("base64")),
            ("data", text("AA==")),
            ("x", Value::Null),
        ]),
    ] {
        assert!(
            matches!(to_proto(&value, true).kind, Some(Kind::Object(_))),
            "{value:?}"
        );
        assert_eq!(through_the_wire(&value, true), value);
    }
    let nested = Value::Array(vec![object(&[
        ("encoding", text("base64")),
        ("data", text("AQI=")),
    ])]);
    let Some(Kind::List(list)) = to_proto(&nested, true).kind else {
        panic!()
    };
    assert_eq!(list.values[0].kind, Some(Kind::Binary(vec![1, 2])));
}

#[test]
fn a_value_without_a_kind_reads_as_null() {
    assert_eq!(from_proto(proto::Value { kind: None }), Value::Null);
}
