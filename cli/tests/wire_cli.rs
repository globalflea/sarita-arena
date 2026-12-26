// Copyright (c) 2026 the Sarita project authors

//! `wire decode` and `wire encode`: one message each way, and what is refused.
//!
//! `wire check`: the summary, the JSON, the mistakes with their carets, and the exit codes: 0 valid, 1 mistakes, 2 a
//! file that cannot be read or bad usage.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Exit code, standard output, standard error.
fn wire(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .arg("wire")
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
        .output()
        .expect("start the tool");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        output.status.code().unwrap_or(-1),
        text(&output.stdout),
        text(&output.stderr),
    )
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("arena-wire-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

#[test]
fn a_valid_description_is_summarised_with_exit_code_0() {
    let (code, out, err) = wire(&["check", "Protocols/modbus-tcp/protocol.awire"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        "✅ 'Protocols/modbus-tcp/protocol.awire' is valid
   protocol:  modbus-tcp
   transport: tcp, big-endian, most significant bit first
   exchange:  request Request, response Response, paired by 'transaction'
   messages:  ReadHoldingRequest, ReadHoldingResponse, WriteSingle, Refusal
   types:     7, text encodings: 0, files: 1
"
    );
}

#[test]
fn json_prints_only_the_model() {
    let (code, out, err) = wire(&["check", "Protocols/report-stream/protocol.awire", "--json"]);
    assert_eq!((code, err.as_str()), (0, ""));
    let model: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(model["name"], "report-stream");
    assert_eq!(model["message"], "Block");
}

#[test]
fn mistakes_are_listed_with_carets_and_exit_code_1() {
    let dir = scratch("mistakes");
    std::fs::write(dir.join("types.awire"), "struct A {\n\tx: u65,\n}\n").expect("write");
    let main = dir.join("main.awire");
    let text = "import \"types.awire\";
protocol \"p\" { endian: big; bits: msb_first; transport: udp; message: M; }
message M { a: A, b: Missing }
";
    std::fs::write(&main, text).expect("write");
    let main = main.display().to_string();
    let types = dir.join("types.awire").display().to_string();
    let (code, out, err) = wire(&["check", &main]);
    assert_eq!((code, out.as_str()), (1, ""));
    let expected = format!(
        "❌ {main}:3:22: unknown type `Missing` (expected a primitive type (`u1` to `u64`, `i1` to `i64`, `bool`, `f32`, `f64`, `bytes`, `text(n)`) or a declared one)
   message M {{ a: A, b: Missing }}
                        ^
❌ {types}:2:5: the width of `u65` is out of range (expected 1 to 64 bits)
   \tx: u65,
   \t   ^
2 mistakes in '{main}'
"
    );
    assert_eq!(err, expected);
}

#[test]
fn an_unreadable_file_and_bad_usage_are_exit_code_2() {
    let (code, _, err) = wire(&["check", "no-such-file.awire"]);
    assert_eq!(code, 2);
    assert!(
        err.starts_with("❌ Cannot read 'no-such-file.awire': "),
        "{err}"
    );
    let dir = scratch("bytes");
    let binary = dir.join("binary.awire");
    std::fs::write(&binary, [0xFF, 0xFE, 0x00]).expect("write");
    let (code, _, err) = wire(&["check", &binary.display().to_string()]);
    assert_eq!(code, 2);
    assert!(err.contains("it is not UTF-8 text"), "{err}");
    let (code, _, err) = wire(&["check"]);
    assert_eq!(code, 2);
    assert!(
        err.contains("missing a description (.awire) for 'wire check'"),
        "{err}"
    );
    let (code, _, err) = wire(&["check", "a.awire", "--jsn"]);
    assert_eq!(code, 2);
    assert!(
        err.contains("Unknown option for 'wire check': --jsn"),
        "{err}"
    );
    let (code, out, _) = wire(&["paint"]);
    assert_eq!(code, 2);
    assert!(out.starts_with("Usage:"), "{out}");
}

#[test]
fn a_message_is_encoded_and_decoded() {
    let dir = scratch("codec");
    let file = dir.join("points.awire");
    let text = "protocol \"p\" { endian: big; bits: msb_first; transport: udp; message: Points; }
message Points { count: u8 @count_of(items), items: [Point] }
struct Point { x: i8, y: i8 }
struct Any { _: u4, kind: u4, body: match kind { 1 => Points, _ => bytes } }
";
    std::fs::write(&file, text).expect("write");
    let file = file.display().to_string();
    let run = |sub: &str, ty: &str, message: &str| wire(&[sub, &file, ty, message]);
    let value = r#"{"items": [{"x": 1, "y": -1}]}"#;
    let (code, out, err) = run("encode", "Points", value);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "0101ff\n", ""));
    let (code, out, err) = run("decode", "Points", "01 01FF");
    assert_eq!((code, err.as_str()), (0, ""));
    let decoded: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(
        decoded,
        serde_json::from_str::<serde_json::Value>(value).expect("JSON")
    );
    let (code, out, err) = run("decode", "Any", "11 0101ff");
    assert_eq!(code, 0);
    assert!(out.contains("\"body\": {"), "{out}");
    assert_eq!(
        err,
        "message: Points\nnote: `_`: byte 0, bit 0: a spare is not zero: 1\n"
    );
    let any = r#"{"body": {"items": []}}"#;
    let (code, out, _) = wire(&["encode", &file, "Any", any, "--message", "Points"]);
    assert_eq!((code, out.as_str()), (0, "0100\n"));
    let (code, _, err) = wire(&["encode", &file, "Any", any, "--message", "Lines"]);
    assert_eq!(code, 2);
    assert!(err.contains("`Lines` is not a message"), "{err}");
    for (sub, ty, message, expected, text) in [
        (
            "decode",
            "Points",
            "0201ff",
            1,
            "`count`: byte 0, bit 0: count mismatch",
        ),
        (
            "encode",
            "Points",
            r#"{"items": [{"x": 1}]}"#,
            1,
            "`items[0].y`: missing",
        ),
        (
            "decode",
            "Other",
            "01",
            2,
            "the description has no type `Other`",
        ),
        (
            "decode",
            "Points",
            "012",
            2,
            "not pairs of hexadecimal digits: '012'",
        ),
        ("encode", "Points", "{", 2, "not JSON"),
    ] {
        let (code, out, err) = run(sub, ty, message);
        assert_eq!((code, out.as_str()), (expected, ""), "{sub} {ty} {message}");
        assert!(err.contains(text), "'{text}' not in '{err}'");
    }
    let (code, _, err) = wire(&["decode", &file]);
    assert_eq!(code, 2);
    assert!(
        err.contains("'wire decode' takes a description (.awire), a type and"),
        "{err}"
    );
}
