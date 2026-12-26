// Copyright (c) 2026 the Sarita project authors

//! The model as JSON: the keys and forms that the two packs do not use.

mod common;

use common::valid;
use sarita_arena_wire::parse;
use serde_json::{Value, json};

/// The field `name` of the first type, as JSON.
fn field(model: &Value, name: &str) -> Value {
    let members = model["types"][0]["members"].as_array().expect("members");
    let found = members.iter().find(|m| m["field"]["name"] == name);
    found.expect("the field")["field"].clone()
}

#[test]
fn the_orders_of_a_little_endian_protocol() {
    let text = "protocol \"p\" { endian: little; bits: lsb_first; transport: udp; message: M; }
message M { a: u16, b: u16 @endian(big) }";
    let model = parse("t.awire", text).unwrap().to_json();
    assert_eq!(model["endian"], "little");
    assert_eq!(model["bits"], "lsb_first");
    assert_eq!(field(&model, "a").get("endian"), None);
    assert_eq!(field(&model, "b")["endian"], "big");
}

#[test]
fn constants_scales_checksums_and_encodings() {
    let model = valid(
        "message M { big: u64 = 0xffff_ffff_ffff_ffff, low: i8 = -5, half: f32 = 1 / 2, on: bool = false, _: u7,
             t: i16 @scale(1 / 4) @offset(-3), little: u16 @endian(little), name: text(2, ascii) = \"ok\", wide: text(3, utf8),
             data: bytes(2) = \"0aff\", sum: u8 @checksum(xor8, of: big..data) }",
    )
    .to_json();
    let constant = |name| field(&model, name)["constant"].clone();
    assert_eq!(constant("big"), json!(u64::MAX));
    assert_eq!(constant("low"), json!(-5));
    assert_eq!(constant("half"), json!({"numerator": 1, "denominator": 2}));
    assert_eq!(constant("on"), json!(false));
    assert_eq!(constant("data"), json!("0aff"));
    assert_eq!(
        field(&model, "half")["type"],
        json!({"kind": "float", "bits": 32})
    );
    let scaled = field(&model, "t");
    assert_eq!(scaled["scale"], json!({"numerator": 1, "denominator": 4}));
    assert_eq!(scaled["offset"], json!({"numerator": -3, "denominator": 1}));
    assert_eq!(field(&model, "little")["endian"], "little");
    assert_eq!(
        field(&model, "name")["type"],
        json!({"kind": "text", "length": 2, "encoding": "ascii"})
    );
    assert_eq!(constant("name"), json!("ok"));
    assert_eq!(field(&model, "wide")["type"]["encoding"], "utf8");
    assert_eq!(
        field(&model, "sum")["derived"],
        json!({"kind": "checksum", "algorithm": "xor8", "of": {"from": "big", "to": "data"}})
    );
}
