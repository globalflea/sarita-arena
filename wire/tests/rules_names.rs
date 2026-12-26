// Copyright (c) 2026 the Sarita project authors

//! Rules about names, values and annotations: each breaks in one place, and the error points there.

mod common;

use common::fails;

#[test]
fn unknown_names_are_errors_where_they_are_written() {
    fails("message M { a: §Missing }", "unknown type `Missing`");
    fails("message M { a: [§Missing; 2] }", "unknown type `Missing`");
    fails(
        "message M { k: u8, a: match k { 1 => §Missing } }",
        "unknown type `Missing`",
    );
    fails(
        "message M { a: text(2, §Missing) }",
        "unknown encoding `Missing`",
    );
    fails(
        "message M { a: §E } encoding E { 1 => 'a' }",
        "`E` is an encoding, not a type",
    );
    fails(
        "message M { a: u8 @length_of(§missing), b: u8 }",
        "unknown field `missing`",
    );
    fails(
        "message M { a: match §missing { 1 => u8 } }",
        "unknown field `missing`",
    );
    fails(
        "message M { a: u8 @§lenght_of(self) }",
        "unknown annotation `@lenght_of` (expected `@endian`",
    );
}

#[test]
fn names_are_declared_once() {
    fails(
        "message M { a: u8 } struct §M { b: u8 }",
        "`M` is declared twice (first at t.awire:2:9)",
    );
    fails(
        "message M { a: u8 } encoding §M { 1 => 'a' }",
        "`M` is declared twice",
    );
    fails(
        "message M { a: u8, presence(bits: 8) { 1 => §a: u8 } }",
        "the field `a` is declared twice (first at line 2)",
    );
    fails(
        "message M { c: C } chain C { part { a: u7 } part { §a: u7 } }",
        "the field `a` is declared twice",
    );
    fails(
        "message M { a: u8 enum { x = 1, §x = 2 } }",
        "the value `x` is named twice",
    );
    fails(
        "message M { a: u8 @unit(\"m\") @§unit(\"s\") }",
        "a second `@unit`",
    );
    fails(
        "message M { a: u8 } encoding §utf8 { 1 => 'a' }",
        "`utf8` is a built-in encoding",
    );
}

#[test]
fn widths_and_counts_have_bounds() {
    fails("message M { a: §u0 }", "the width of `u0` is out of range");
    fails(
        "message M { a: §i65 }",
        "the width of `i65` is out of range (expected 1 to 64 bits)",
    );
    fails(
        "message M { a: §u99999999999 }",
        "the width of `u99999999999` is out of range",
    );
    fails("message M { a: [u8; §0] }", "0 is not a number of elements");
    fails(
        "message M { a: bytes(§1 / 2) }",
        "1 / 2 is not a number of bytes",
    );
    fails(
        "message M { a: text(§2^30) }",
        "1073741824 is not a number of characters",
    );
    fails(
        "message §M { a: [[u64; 2^24]; 2^24] }",
        "`M` is larger than 4294967296 bits",
    );
}

#[test]
fn values_fit_their_field() {
    fails(
        "message M { a: u8 §= 256 }",
        "the constant 256 does not fit `u8`",
    );
    fails(
        "message M { a: i8 §= -129 }",
        "the constant -129 does not fit `i8`",
    );
    fails(
        "message M { a: u8 §= 1 / 2 }",
        "the constant 1 / 2 does not fit `u8`",
    );
    fails("message M { a: u8 §= true }", "(expected a number)");
    fails("message M { a: [u8; 2] §= 1 }", "(expected no constant");
    fails(
        "message M { a: text(3) §= \"AB\" }",
        "the constant is 2 long, the field 3",
    );
    fails(
        "message M { a: text(1, E) §= \"z\" } encoding E { 1 => 'a' , 255 => 'b' }",
        "the character 'z' is not in the field's encoding",
    );
    fails(
        "message M { a: bytes(2) §= \"0a\" }",
        "the constant is not 2 bytes",
    );
    fails(
        "message M { a: u2 enum { x = §4 }, _: u6 }",
        "4 does not fit `u2`",
    );
    fails(
        "message M { a: u8 enum { x = 1, y = §1 } }",
        "the value 1 already has a name",
    );
    fails(
        "message M { a: bytes(1) §enum { x = 1 } }",
        "named values on a field that is not an integer",
    );
}

#[test]
fn an_encodings_codes_and_characters_do_not_overlap() {
    let encoding = |codes: &str| format!("message M {{ a: u8 }} encoding E {{ {codes} }}");
    fails(
        &encoding("1..=5 => 'a'..='e', §5 => 'x'"),
        "the code 5 is given twice in this encoding",
    );
    fails(
        &encoding("1..=5 => 'a'..='e', 6 => §'c'"),
        "the character 'c' is given twice in this encoding",
    );
    fails(
        &encoding("1..=5 => §'a'..='c'"),
        "not equally many (expected 5 characters in a row)",
    );
    fails(&encoding("§5..=1 => 'a'"), "the range 5..=1 is backwards");
    fails(&encoding("§-1 => 'a'"), "the code -1");
    fails(
        "message M { a: u8 } encoding §E { }",
        "the encoding `E` has no codes",
    );
}

#[test]
fn an_annotation_fits_its_field_and_has_its_arguments() {
    for (field, message) in [
        ("a: u8 @§endian(little)", "without a byte order"),
        ("a: u16 @endian(§middle)", "wrong arguments for `@endian`"),
        ("a: u16 @§endian", "wrong arguments for `@endian`"),
        ("a: bytes(1) @§unit(\"m\")", "a field that is a number"),
        ("a: u8 @unit(§1)", "wrong arguments for `@unit`"),
        (
            "a: bytes(1) @§scale(2)",
            "`@scale` on a field it cannot scale",
        ),
        (
            "a: u64 @§scale(2)",
            "(expected an integer of at most 53 bits)",
        ),
        ("a: u8 @§scale(0)", "a scale of 0 loses the value"),
        ("a: u8 @§offset(2^70)", "is too large"),
        (
            "a: u8 @§digits(octal, 4)",
            "do not fill this field (expected a field of type `u12`)",
        ),
        ("a: u8 @digits(§decimal, 2)", "unknown base `decimal`"),
        ("a: u8 @digits(§4)", "wrong arguments for `@digits`"),
        ("a: i8 @§length_of(self)", "not an unsigned integer"),
        ("a: u12 @§endian(little), _: u4", "without a byte order"),
        ("a: bool @§pairs, _: u7", "not an unsigned integer"),
        ("a: u8 @§scale(1 / 2^70)", "is too large"),
        ("a: u8 @§digits(hex, 17)", "1 to 64 bits of digits"),
        (
            "a: u8 @digits(hex, 2) @§offset(1)",
            "scaling cannot be combined with `@digits`",
        ),
        ("a: u8 @length_of(§1)", "wrong arguments for `@length_of`"),
        (
            "a: u8 enum { x = 1 } @§scale(2)",
            "scaling cannot be combined with `enum`",
        ),
        (
            "a: u8 = 1 @§length_of(self)",
            "`@length_of` cannot be combined with a constant",
        ),
    ] {
        fails(&format!("message M {{ {field} }}"), message);
    }
}

#[test]
fn a_spare_says_nothing() {
    for (field, rest) in [
        ("§_: u8 = 1", ""),
        ("§_: u8 @unit(\"m\")", ""),
        ("§_: u8 enum { x = 1 }", ""),
        ("§_: bytes", ""),
        ("§_: A", "struct A { x: u8 }"),
        ("presence(bits: 8) { 1 => §_: u8 }", ""),
    ] {
        fails(
            &format!("message M {{ {field} }} {rest}"),
            "this cannot be a spare field",
        );
    }
}

#[test]
fn constants_of_every_type_fit_it() {
    fails("message M { a: f32 §= true }", "(expected a number)");
    fails(
        "message M { a: bool §= 1, _: u7 }",
        "(expected `true` or `false`)",
    );
    fails(
        "message M { a: text(1) §= \"é\" }",
        "is not in the field's encoding",
    );
    fails(
        "message M { a: text(1, utf8) §= \"é\" }",
        "the constant is 2 long, the field 1",
    );
    fails(
        "message M { a: bytes(1) §= \"0g\" }",
        "the constant is not 1 bytes",
    );
    fails(
        "message M { a: bytes(1) §= 1 }",
        "(expected a string of hexadecimal digits)",
    );
}
