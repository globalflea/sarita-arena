// Copyright (c) 2026 the Sarita project authors

//! Annotations, tuples and constants written in a form that the language does not have.

mod common;

use common::{UDP, fails, field, valid};
use sarita_arena_wire::model::Constant;
use sarita_arena_wire::{load, name_of, parse};

#[test]
fn an_annotation_with_the_wrong_kind_of_argument_shows_its_form() {
    for (declarations, form) in [
        (
            "message M { n: u8 @count_of(§3), a: [u8] }",
            "@count_of(items)",
        ),
        (
            "message M { n: u8 @length_of(§3), a: bytes }",
            "@length_of(self)",
        ),
        (
            "message M { a: u8, c: u8 @checksum(§3, of: a) }",
            "@checksum(algorithm, of: first..last)",
        ),
        (
            "message M { a: u8, c: u8 @checksum(§xor8, of: 3) }",
            "@checksum(algorithm, of: first..last)",
        ),
        ("message M { a: u8 @scale(§name) }", "@scale(1 / 128)"),
        ("message M { a: u8 @digits(§3, 2) }", "@digits("),
    ] {
        fails(declarations, form);
    }
}

#[test]
fn a_tuple_has_two_or_more_fields_that_can_be_read() {
    fails(
        "message M { a: u8, b: §match (a) { (1) => u8 } }",
        "a tuple of fewer than two fields",
    );
    fails(
        "message M { a: u8, b: match (a, §3) { (1, 2) => u8 } }",
        "expected",
    );
    fails(
        "message M { a: u8, c: u8, b: match (a, c) { (1, §;) => u8 } }",
        "expected",
    );
}

#[test]
fn constants_are_written_once_and_text_may_have_escapes() {
    fails(
        "message M { a: u8 = 1 §= 2 }",
        "a second constant for this field",
    );
    fails("message M { a: text(1) §= 3 }", "a string");
    let p = valid("message M { a: text(7) = \"\\0\\r\\n\\t\\\\\\\"\\'\" }");
    let constant = field(&p, "M", "a").constant;
    assert_eq!(constant, Some(Constant::Text("\0\r\n\t\\\"'".into())));
}

#[test]
fn annotations_and_enums_that_say_nothing_or_too_much() {
    fails(
        "message M { a: u8 @pairs(§1) }",
        "wrong arguments for `@pairs`",
    );
    fails("message M { a: u8 §enum { } }", "an `enum` without values");
    fails("message M { a: bool @§endian(big), _: u7 }", "expected");
}

#[test]
fn a_presence_map_and_what_runs_to_the_end() {
    fails(
        "message M { data: bytes, §presence(bits: 8) { 1 => a: u8 } }",
        "this comes after data, which runs to the end",
    );
    fails(
        "message M { presence(bits: 8) { 1 => a: bytes } §b: bytes }",
        "this comes after a presence map, which runs to the end",
    );
}

#[test]
fn the_report_shows_each_mistake_with_its_line_and_counts_them() {
    let text = format!("{UDP}message M {{ a: u65 }}");
    let failure = parse("t.awire", &text).unwrap_err();
    assert_eq!(
        failure.report("t.awire"),
        "❌ t.awire:2:16: the width of `u65` is out of range (expected 1 to 64 bits)
   message M { a: u65 }
                  ^
1 mistake in 't.awire'"
    );
    let many = "a: u65, ".repeat(150);
    let failure = parse("t.awire", &format!("{UDP}message M {{ {many} }}")).unwrap_err();
    let report = failure.report("t.awire");
    let last = report.lines().last().unwrap_or_default();
    assert!(
        last.ends_with(" mistakes in 't.awire' (the first 100 shown)"),
        "{last}"
    );
    let gone = std::path::Path::new("no-such-folder/protocol.awire");
    let report = load(gone).unwrap_err().report("ignored");
    let start = "❌ Cannot read 'no-such-folder/protocol.awire': ";
    assert!(report.starts_with(start), "{report}");
    // A folder can be opened, but not read.
    let report = load(&std::env::temp_dir()).unwrap_err().report("ignored");
    assert!(report.starts_with("❌ Cannot read "), "{report}");
}

#[test]
fn the_name_of_a_description_is_found_in_spite_of_mistakes() {
    let folder = std::env::temp_dir().join(format!("arena-name-of-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("protocol.awire");
    for (text, name) in [
        (
            "message M { a: u65 }\nprotocol \"found\" { endian: }",
            Some("found"),
        ),
        ("struct {", None),
        ("protocol { }", None),
    ] {
        std::fs::write(&file, text).unwrap();
        assert_eq!(name_of(&file).as_deref(), name, "{text}");
    }
    std::fs::write(&file, vec![b' '; sarita_arena_wire::limits::FILE_BYTES + 1]).unwrap();
    assert_eq!(name_of(&file), None);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(name_of(&file), None);
}
