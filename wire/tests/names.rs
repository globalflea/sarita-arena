// Copyright (c) 2026 the Sarita project authors

//! Names: every word can be a field's name, backticks quote any name.

mod common;

use common::{UDP, fails, field, valid};
use sarita_arena_wire::model::{Derived, Region, Type};
use sarita_arena_wire::parse;

const WORDS: [&str; 34] = [
    "struct",
    "message",
    "chain",
    "presence",
    "match",
    "encoding",
    "part",
    "enum",
    "protocol",
    "import",
    "u8",
    "i24",
    "u64",
    "bool",
    "f32",
    "f64",
    "bytes",
    "text",
    "extended",
    "bits",
    "endian",
    "transport",
    "request",
    "response",
    "pair",
    "by",
    "datagram",
    "self",
    "rest",
    "of",
    "true",
    "false",
    "big",
    "tcp",
];

#[test]
fn every_word_of_the_language_is_a_field_name() {
    for word in WORDS {
        let protocol = valid(&format!("message M {{ {word}: u8, other: u8 }}"));
        assert_eq!(field(&protocol, "M", word).ty, Type::Unsigned(8), "{word}");
        // As the last field, in a presence map, in a chain, and as a named value.
        valid(&format!("message M {{ other: u8, {word}: u8 }}"));
        valid(&format!(
            "message M {{ presence(bits: 8) {{ 1 => {word}: u8 }} }}"
        ));
        valid(&format!(
            "message M {{ c: C }} chain C {{ part {{ {word}: u7 }} }}"
        ));
        valid(&format!("message M {{ a: u8 enum {{ {word} = 1 }} }}"));
        // Named by an annotation and by a `match`.
        valid(&format!(
            "message M {{ {word}: u8, sum: u8 @checksum(sum8, of: {word}), a: match {word} {{ 1 => u8, _ => bytes }} }}"
        ));
    }
}

#[test]
fn the_design_notes_example_of_words_as_names_is_valid() {
    let protocol = valid(
        "message M { message: u8, match: u16, bytes: bytes(4), length: u16 @length_of(rest) }",
    );
    assert_eq!(field(&protocol, "M", "bytes").ty, Type::Bytes(Some(4)));
}

#[test]
fn backticks_quote_a_name_wherever_one_is_written() {
    let text = "protocol \"p\" { endian: big; bits: msb_first; transport: udp;
            request: `a message`; response: `u8`; pair by `x-id`; }
        message `a message` { `x-id`: u16 @pairs, `2nd size`: u16 @length_of(`2nd value`), `2nd value`: bytes,
            size: u8 @length_of(`first.one`..`last``one`), `first.one`: u8, `last``one`: `a struct` }
        message `u8` { `x-id`: u16 @pairs, `match`: u8 enum { `not yet` = 0 },
            kind: match `match` { 1 => `a struct`, _ => text(2, `my-code`) } }
        struct `a struct` { n: u8 @count_of(`the items`), `the items`: [`a chain`] }
        chain `a chain` { part { `_`: u7 } }
        encoding `my-code` { 1..=26 => 'A'..='Z', 200 => ' ' }";
    let protocol = parse("t.awire", text).unwrap_or_else(|e| panic!("{e}"));
    let size = field(&protocol, "a message", "2nd size").derived;
    let Some(Derived::Length {
        of: Region::Fields { to, .. },
    }) = size
    else {
        panic!("a length");
    };
    assert_eq!(to.name, "2nd value");
    field(&protocol, "a message", "last`one");
    field(&protocol, "a chain", "_");
    let kind = field(&protocol, "u8", "match").enumeration;
    assert_eq!(kind.first().map(|v| v.name.as_str()), Some("not yet"));
}

#[test]
fn a_bare_and_a_quoted_name_are_the_same_name() {
    valid("message M { size: u8 @length_of(`data`), data: bytes }");
    valid("message M { a: `Inner` } struct Inner { x: u8 }");
    fails(
        "message M { a: u8, §`a`: u8 }",
        "the field `a` is declared twice",
    );
}

#[test]
fn self_and_rest_in_backticks_are_fields() {
    let protocol = valid("message M { n: u8 @length_of(`self`), self: bytes }");
    let derived = field(&protocol, "M", "n").derived;
    assert!(matches!(
        derived,
        Some(Derived::Length {
            of: Region::Fields { .. }
        })
    ));
    let protocol = valid("message M { n: u8 @length_of(self), self: bytes }");
    let derived = field(&protocol, "M", "n").derived;
    assert_eq!(derived, Some(Derived::Length { of: Region::Whole }));
}

#[test]
fn a_type_cannot_take_a_word_that_means_something_where_types_are_written() {
    for word in ["u8", "i99", "bool", "f32", "bytes", "text", "match"] {
        fails(
            &format!("message M {{ a: u8 }} struct §{word} {{ x: u8 }}"),
            "is a word of the language where a type is written",
        );
        valid(&format!(
            "message M {{ a: `{word}` }} struct `{word}` {{ x: u16 }}"
        ));
    }
    // Other keywords are ordinary type names.
    valid("message M { a: struct, b: presence } struct struct { x: u8 } struct presence { x: u8 }");
}

#[test]
fn names_that_are_no_names_are_errors() {
    fails("message M { §2nd: u8 }", "invalid number `2nd`");
    fails("message M { a§-b: u8 }", "unexpected `-` (expected `:`)");
    fails("message M { §é: u8 }", "a name in backticks");
    fails("message M { §``: u8 }", "may not be empty");
    fails("message M { a: u8 enum { §_ = 1 } }", "a value's name");
    fails("message M { a: u8 }\nstruct §_ { x: u8 }", "a type's name");
    let failure =
        parse("t.awire", &format!("{UDP}message M {{ `a: u8 }}\n")).expect_err("an open backtick");
    assert!(failure.to_string().contains("2:13: unterminated name"));
}
