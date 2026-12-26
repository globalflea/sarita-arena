// Copyright (c) 2026 the Sarita project authors

//! Rules about where things are and end: references, presence maps, chains, choices, recursion, whole bytes.

mod common;

use common::{fails, fails_with, valid};

#[test]
fn a_measured_field_comes_after_the_one_that_measures_it() {
    fails(
        "message M { b: bytes(1), a: u8 @length_of(§b) }",
        "`b` is not a later field",
    );
    fails(
        "message M { a: u8 @count_of(§a) }",
        "`a` is not a later field",
    );
    fails(
        "message M { a: u8 @length_of(§c..b), b: u8, c: u8 }",
        "`c` comes after `b`",
    );
    fails(
        "message M { a: u8 @count_of(§b), b: [u8; 2] }",
        "`b` has no elements to count",
    );
    fails(
        "message M { a: u8 @length_of(§b), presence(bits: 8) { 1 => b: u8 } }",
        "the field `b` is optional",
    );
    fails(
        "message M { a: u8 @length_of(c), §b: u8 @length_of(c), c: bytes }",
        "another field of this struct already measures the same",
    );
}

#[test]
fn a_checksum_names_its_algorithm_and_other_fields() {
    fails(
        "message M { a: u8, b: u16 @checksum(§crc99, of: a) }",
        "unknown checksum algorithm `crc99` (expected `crc16_modbus`",
    );
    fails(
        "message M { a: u8, b: u8 @checksum(§crc32, of: a) }",
        "`crc32` does not fit this field (expected a field of type `u32`)",
    );
    fails(
        "message M { a: u8, b: u8 @checksum(sum8, of: §a..b) }",
        "a checksum cannot cover its own field",
    );
    fails(
        "message M { a: u8, b: u8 @checksum(§sum8) }",
        "wrong arguments for `@checksum`",
    );
    fails(
        "message M { a: u4, _: u4, §b: u8 @checksum(sum8, of: a) }",
        "what this checksum covers is not always a whole number of bytes",
    );
}

#[test]
fn a_selector_is_an_earlier_field_with_a_raw_value() {
    fails(
        "message M { b: match §a { 1 => u8 }, a: u8 }",
        "the selector `a` is not an earlier field (expected a field declared before this one)",
    );
    fails(
        "message M { a: bytes(1), b: match §a { 1 => u8 } }",
        "`a` cannot select",
    );
    fails(
        "message M { a: u8 @scale(2), b: match §a { 1 => u8 } }",
        "`a` cannot select",
    );
    fails(
        "message M { presence(bits: 8) { 1 => a: u8 }, b: match §a { 1 => u8 } }",
        "the field `a` is optional",
    );
}

#[test]
fn arms_fit_the_selector_and_do_not_overlap() {
    let arms = |arms: &str| format!("message M {{ a: u8, c: bool, _: u7, b: match {arms} }}");
    fails(
        &arms("a { §256 => u8 }"),
        "256 does not fit the selector's `u8`",
    );
    fails(&arms("a { §4..=2 => u8 }"), "the range 4..=2 is backwards");
    fails(
        &arms("a { 1..=5 => u8, §5 => u16 }"),
        "overlaps the one at line 2",
    );
    fails(&arms("a { _ => u8, §5 => u16 }"), "never reached");
    fails(&arms("a { §true => u8 }"), "the selector is not a `bool`");
    fails(&arms("c { §1 => u8 }"), "the selector is a `bool`");
    fails("message M { a: u8, b: §match a { } }", "without arms");
    fails(
        &arms("(a, c) { (1, _) => u8, §(_, true) => u16 }"),
        "overlaps",
    );
    fails(&arms("(a, c) { §(1, true, 2) => u8 }"), "a tuple of 3");
    fails(&arms("(a, c) { §1 => u8 }"), "a tuple of 2 values");
    fails(
        &arms("a { 1 => §match c { true => u8 } }"),
        "goes into a struct",
    );
}

#[test]
fn presence_slots_are_in_range_and_in_order() {
    let map = |form: &str, slots: &str| format!("message M {{ presence({form}) {{ {slots} }} }}");
    fails(
        &map("bits: 8", "8 => a: u8, §9 => b: u8"),
        "slot 9 is out of range (expected a whole number from 1 to 8)",
    );
    fails(&map("bytes: 2", "§17 => b: u8"), "slot 17 is out of range");
    fails(
        &map("bits: 7, extended", "§0 => b: u8"),
        "slot 0 is out of range",
    );
    valid(&map("bits: 7, extended", "9 => b: u8"));
    fails(
        &map("bits: 8", "2 => a: u8, §2 => b: u8"),
        "slot 2 is used twice",
    );
    fails(
        &map("bits: 8", "2 => a: u8, §1 => b: u8"),
        "slot 1 comes after slot 2",
    );
    fails(&map("bits: §8, extended", "1 => a: u8"), "out of range");
    fails("message M { §presence(bits: 8) { } }", "without members");
    fails("message M { §presence(size: 8) { 1 => a: u8 } }", "bitmap");
    fails(
        &map("bits: 8", "1 => a: u8 §= 1"),
        "a constant in a presence map or a chain",
    );
}

#[test]
fn a_chain_part_leaves_one_bit_of_its_last_byte() {
    let chain = |part: &str| format!("message M {{ c: C }} chain C {{ {part} }}");
    fails(
        &chain("part { a: u7 } §part { a2: u8 }"),
        "this part has 8 bits (expected a whole number of bytes less one bit",
    );
    fails(&chain("§part { }"), "this part has 0 bits");
    valid(&chain("part { a: u15 }"));
    fails(
        "message M { c: C } struct V { x: [u8] } chain C { part { §a: V } }",
        "a field of a chain has no fixed size",
    );
    fails(
        "message M { c: C } chain §C { }",
        "the chain `C` has no parts",
    );
}

#[test]
fn a_message_is_a_whole_number_of_bytes() {
    fails(
        "message §M { a: u7 }",
        "the message `M` is not always a whole number of bytes",
    );
    fails(
        "message §M { k: u8, a: match k { 1 => u4, _ => u8 } }",
        "is not always a whole number of bytes",
    );
    fails(
        "message §M { n: u8 @count_of(a), a: [u4] }",
        "is not always a whole number of bytes",
    );
    // The struct's own size does not have to be, as long as the message is.
    valid("message M { a: S, b: u4 } struct S { x: u4 }");
}

#[test]
fn what_a_length_measures_is_whole_bytes() {
    fails(
        "message M { §n: u8 @length_of(a), a: S, _: u4 } struct S { x: u4 }",
        "what this length measures is not always a whole number of bytes",
    );
    fails(
        "message M { _: u4, §n: u8 @length_of(rest), _: u4, a: bytes }",
        "does not end at a byte",
    );
    // An array that fills its length may have elements of any size.
    valid("message M { n: u8 @length_of(a), a: [bool] }");
}

#[test]
fn nothing_follows_what_runs_to_the_end() {
    fails(
        "message M { a: bytes, b: u8, §c: [u8] }",
        "this comes after a, which runs to the end of its region",
    );
    fails(
        "message M { s: S, §b: bytes } struct S { a: [u8] }",
        "this comes after s",
    );
    fails(
        "message M { presence(bits: 8) { 1 => a: bytes, 2 => §b: u8 } }",
        "this comes after a",
    );
    fails(
        "message M { a: S } struct S { b: bytes, §n: u8 @length_of(self) }",
        "this comes after b",
    );
    fails(
        "message M { n: u8 @length_of(a..c), a: bytes, §b: bytes, c: u8 }",
        "this comes after a",
    );
    valid("message M { a: bytes, b: u8, c: u16 @checksum(crc16_modbus, of: a..b) }");
    valid("message M { s: S, c: u8 } struct S { a: [u8], b: bytes(2) }");
    valid("message M { n: u8 @length_of(a..c), a: u8, b: bytes, c: u8, d: bytes }");
    valid("message M { n: u8 @length_of(a), a: bytes, b: u8 }");
    valid("message M { s: S, b: u8 } struct S { n: u8 @length_of(self), a: [u8] }");
    fails(
        "message M { §a: [S] } struct S { x: bytes }",
        "the elements of this array have no end of their own",
    );
    fails(
        "message M { §a: [S] } struct S { }",
        "the elements of this array can be empty",
    );
    fails(
        "message M { §a: [S] } struct S { n: u8 @length_of(rest), x: bytes(1) }",
        "an array element holds a `@length_of(rest)`",
    );
}

#[test]
fn recursion_has_a_bound() {
    fails(
        "message M { a: u8, §b: M }",
        "`M` contains itself without a bound",
    );
    fails(
        "message M { §a: A } struct A { b: M }",
        "`M` contains itself without a bound",
    );
    fails(
        "message M { n: u8 @count_of(a), §a: [M] }",
        "`M` contains itself without a bound",
    );
    fails(
        "message M { n: u8 @length_of(self), §b: M }",
        "`M` contains itself without a bound",
    );
    valid("message M { n: u16 @length_of(self), inner: [M] }");
    valid("message M { n: u16 @length_of(inner), inner: [M] }");
    valid(
        "message M { t: Tree } struct Tree { n: u8 @length_of(self), presence(bits: 8) { 1 => left: Tree, 2 => right: Tree } }",
    );
}

#[test]
fn uneven_integers_need_bytes_and_bits_that_run_the_same_way() {
    let block = "protocol \"p\" { endian: little; bits: msb_first; transport: udp; message: M; }\n";
    fails_with(
        &format!("{block}message M {{ §a: u12, b: u4 }}"),
        &["an integer over 8 bits that is not whole bytes has no order here"],
    );
    let (text, _) = common::marked(&format!("{block}message M {{ a: u16, b: u4, c: u4 }}"));
    assert!(sarita_arena_wire::parse("t.awire", &text).is_ok());
}

#[test]
fn what_is_left_out_of_the_value_and_computed_from_the_choice_cannot_choose() {
    fails(
        "message M { n: u8 @length_of(b), b: match §n { 1 => u8, _ => bytes } }",
        "`n` cannot select (expected an integer or `bool` field without `@scale`, `@offset`, `@length_of` or `@checksum`)",
    );
    fails(
        "message M { a: u8, n: u8 @checksum(sum8, of: a), b: match §n { _ => bytes } }",
        "`n` cannot select",
    );
    // A count is known from its array.
    valid("message M { n: u8 @count_of(a), a: [u8], b: match n { 0 => u8, _ => bytes } }");
    valid("message M { k: u8 = 1, b: match k { 1 => u8 } }");
}

#[test]
fn checksums_do_not_cover_each_other() {
    fails(
        "message M { §a: u8 @checksum(sum8, of: b..c), b: u8 @checksum(sum8, of: a), c: u8 }",
        "this checksum covers another one that covers it",
    );
    // Through a third one; the one before them only covers.
    fails(
        "message M { z: u8 @checksum(sum8, of: a), §a: u8 @checksum(sum8, of: b), b: u8 @checksum(sum8, of: c), c: u8 @checksum(sum8, of: a) }",
        "this checksum covers another one that covers it",
    );
    valid("message M { a: u8 @checksum(sum8, of: b..c), b: u8 @checksum(sum8, of: c), c: u8 }");
}

#[test]
fn lengths_may_share_fields_but_not_measure_the_same() {
    fails(
        "message M { a: u8 @length_of(c..d), §b: u8 @length_of(c..d), c: u8, d: bytes }",
        "another field of this struct already measures the same",
    );
    fails(
        "message M { a: u8 @length_of(self), §b: u8 @length_of(self) }",
        "another field of this struct already measures the same",
    );
    fails(
        "message M { a: u8 @count_of(c), §b: u8 @count_of(c), c: [u8] }",
        "another field of this struct already measures the same",
    );
    // `d` is outside both lengths, so that nothing says where it ends.
    fails(
        "message M { m: u8 @length_of(a..c), n: u8 @length_of(b..c), a: u8, b: bytes, c: u8, d: bytes, §e: bytes }",
        "this comes after d",
    );
    valid(
        "message M { m: u8 @length_of(a..c), n: u8 @length_of(b..c), a: u8, b: bytes, c: u8, d: bytes }",
    );
}

#[test]
fn what_is_left_out_of_the_value_is_not_optional() {
    for (field, message) in [
        ("n: u8 @§length_of(a)", "`@length_of` in a presence map"),
        (
            "n: u8 @§checksum(sum8, of: a)",
            "`@checksum` in a presence map",
        ),
        ("n: u8 @§pairs", "`@pairs` in a presence map"),
    ] {
        fails(
            &format!("message M {{ a: bytes(1), presence(bits: 8) {{ 1 => {field} }} }}"),
            message,
        );
    }
    fails(
        "message M { c: C } chain C { part { a: u7 §= 1 } }",
        "a constant in a presence map or a chain",
    );
}

#[test]
fn the_rest_is_measured_where_every_message_has_it() {
    let inner = "struct S { n: u8 @length_of(rest), x: bytes(1) }";
    fails(
        &format!("message M {{ presence(bits: 8) {{ 1 => §s: S }} }} {inner}"),
        "an optional field holds a `@length_of(rest)`",
    );
    fails(
        &format!("message M {{ k: u8, b: match k {{ §1 => S, _ => u8 }} }} {inner}"),
        "an arm of a `match` holds a `@length_of(rest)`",
    );
    valid(&format!("message M {{ s: S }} {inner}"));
}

#[test]
fn a_part_of_a_chain_has_no_choice() {
    fails(
        "message M { c: C } chain C { part { a: u7, b: §match a { 1 => u8 } } }",
        "a `match` cannot stand here",
    );
}
