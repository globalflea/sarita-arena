// Copyright (c) 2026 the Sarita project authors

//! Rules about how many and how large, each just past its limit, and a few that are easy to miss.

mod common;

use std::path::Path;

use common::{UDP, fails, fails_with, valid};
use sarita_arena_wire::{limits, load_with, parse};

/// `count` pieces of a description, each made from its number.
fn many(count: usize, piece: impl Fn(usize) -> String) -> String {
    (0..count).map(piece).collect()
}

#[test]
fn a_description_has_at_most_so_many_types_members_and_arms() {
    let types = |count| many(count, |n| format!("struct S{n} {{ x: u8 }}\n"));
    // `M` is one of them.
    valid(&format!(
        "message M {{ a: u8 }}\n{}",
        types(limits::TYPES - 1)
    ));
    fails(
        &format!(
            "message M {{ a: u8 }}\n{}struct §Last {{ x: u8 }}",
            types(limits::TYPES - 1)
        ),
        "more than 2000 types",
    );
    let members = |count| many(count, |n| format!("f{n}: u8, "));
    valid(&format!("message M {{ {} }}", members(limits::MEMBERS)));
    fails(
        &format!("message §M {{ {} }}", members(limits::MEMBERS + 1)),
        "more than 1024 members",
    );
    let arms = |count| many(count, |n| format!("{n} => u8, "));
    valid(&format!(
        "message M {{ k: u16, b: match k {{ {} }} }}",
        arms(limits::ARMS)
    ));
    fails(
        &format!(
            "message M {{ k: u16, b: match k {{ {}§9999 => u8 }} }}",
            arms(limits::ARMS)
        ),
        "more than 1024 arms",
    );
}

#[test]
fn a_description_has_at_most_so_many_files() {
    let imports = |count| many(count, |n| format!("import \"f{n}.awire\";\n"));
    let read = |count: usize| {
        let main = format!("{}{UDP}message M {{ a: u8 }}", imports(count));
        let mut reader = |path: &Path| {
            let whole = path == Path::new("main.awire");
            Ok(if whole { main.clone() } else { String::new() })
        };
        load_with(Path::new("main.awire"), &mut reader)
    };
    assert!(read(limits::FILES - 1).is_ok());
    let failure = read(limits::FILES).expect_err("one too many").to_string();
    assert!(
        failure.starts_with("main.awire:256:8: too many imports (at most 32 deep and 256 files)"),
        "{failure}"
    );
}

#[test]
fn a_presence_map_has_at_most_so_many_bits_and_slots() {
    let map =
        |form: &str, slot: &str| format!("message M {{ presence({form}) {{ {slot} => a: u8 }} }}");
    valid(&map("bits: 256", "256"));
    fails(
        &map("bits: §257", "1"),
        "out of range (expected `bits: 7, extended`, `bits: n` or `bytes: n`, at most 256 bits)",
    );
    fails(
        &map("bytes: §33", "1"),
        "the size of the bitmap is out of range",
    );
    fails(
        &map("bits: §0", "1"),
        "the size of the bitmap is out of range",
    );
    valid(&map("bits: 7, extended", "448"));
    fails(
        &map("bits: 7, extended", "§449"),
        "(expected a whole number from 1 to 448)",
    );
}

#[test]
fn only_a_hundred_mistakes_are_listed() {
    let text = format!(
        "{UDP}message M {{ {} }}",
        many(150, |n| format!("f{n}: u65, "))
    );
    let failure = parse("t.awire", &text).expect_err("mistakes");
    assert_eq!(failure.errors().len(), limits::ERRORS);
    assert!(failure.to_string().contains("50 more"), "{failure}");
}

#[test]
fn an_uneven_integer_has_no_order_wherever_it_stands() {
    let block = "protocol \"p\" { endian: big; bits: lsb_first; transport: udp; message: M; }\n";
    for body in [
        "§a: u9, b: u7",
        "§a: [i12; 2]",
        "k: u8, §a: match k { 1 => u8, _ => u20 }, _: u4",
        "c: C } chain C { part { §a: u15 }",
        "presence(bits: 8) { 1 => §a: u12, 2 => b: u8 }, c: S } struct S { x: u4",
    ] {
        // The last is not whole bytes either; it is only looked at here.
        if body.starts_with("presence") || body.starts_with("k:") {
            let (text, places) = common::marked(&format!("{block}message M {{ {body} }}"));
            let failure = parse("t.awire", &text).expect_err("no order");
            let found = failure
                .errors()
                .iter()
                .find(|e| (e.line, e.column) == places[0]);
            assert!(
                found.is_some_and(|e| e.to_string().contains("has no order here")),
                "{failure}"
            );
            continue;
        }
        fails_with(
            &format!("{block}message M {{ {body} }}"),
            &["has no order here"],
        );
    }
}

#[test]
fn a_choice_is_not_an_element_nor_optional() {
    fails(
        "message M { k: u8, a: [match §k { 1 => u8 }; 2] }",
        "unexpected `k`",
    );
    fails(
        "message M { k: u8, presence(bits: 8) { 1 => a: §match k { 1 => u8 } } }",
        "a `match` cannot stand here",
    );
}

#[test]
fn ranges_of_values_and_of_fields_are_written_differently() {
    fails("message M { k: u8, a: match k { 1§..5 => u8 } }", "..=");
    fails(
        "message M { n: u8 @length_of(a§..=b), a: u8, b: u8 }",
        "unexpected `..=`",
    );
}

#[test]
fn a_quoted_name_holds_no_control_characters() {
    fails(
        "message M { §`a\tb`: u8 }",
        "may not be empty or hold control characters",
    );
}

#[test]
fn an_encoding_does_not_reach_across_the_gap_in_unicode() {
    // From U+D7FF the next number that is a character is U+E000, 2049 further on.
    fails(
        "message M { a: u8 } encoding E { 1..=2050 => §'\u{d7ff}'..='\u{e000}' }",
        "the codes and the characters are not equally many",
    );
}
