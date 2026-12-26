// Copyright (c) 2026 the Sarita project authors

//! Rules about the protocol block and the types it names; several mistakes in one file.

mod common;

use common::{TCP, UDP, fails_with, marked};
use sarita_arena_wire::parse;

const M: &str = " message M { a: u8 }";

#[test]
fn the_block_says_everything_once_in_known_words() {
    let block = |settings: &str| format!("protocol \"p\" {{ {settings} }}{M}");
    let all = "endian: big; bits: msb_first; transport: udp;";
    for (settings, message) in [
        (
            "endian: §middle; bits: msb_first; transport: udp; message: M;",
            "unknown value `middle` for `endian`",
        ),
        (
            "endian: big; bits: msb_first; transport: §serial; message: M;",
            "(expected `tcp` or `udp`)",
        ),
        (
            "endian: big; §endian: big; bits: msb_first; transport: udp; message: M;",
            "a second `endian`",
        ),
        (
            &format!("{all} §speed: big; message: M;"),
            "unknown setting `speed`",
        ),
        (
            &format!("{all} message: §Missing;"),
            "unknown type `Missing`",
        ),
        (
            &format!("{all} message: [§M];"),
            "takes one value, not a list",
        ),
        (
            &format!("{all} message: M; datagram: §M;"),
            "(expected `[M]`)",
        ),
        (
            &format!("{all} message §M;"),
            "unexpected `M` (expected `:`)",
        ),
        (
            &format!("{all} request: M; response: M; message: §M;"),
            "cannot be combined",
        ),
        (
            &format!("{all} message: M; pair by §a;"),
            "there is nothing to pair",
        ),
    ] {
        fails_with(&block(settings), &[message]);
    }
    for (settings, message) in [
        (
            "bits: msb_first; transport: udp; message: M;",
            "no `endian`",
        ),
        ("endian: big; transport: udp; message: M;", "no `bits`"),
        (
            "endian: big; bits: msb_first; message: M;",
            "no `transport`",
        ),
        (all, "does not say what is sent"),
        (&format!("{all} request: M;"), "no `response`"),
    ] {
        fails_with(&format!("protocol §\"p\" {{ {settings} }}{M}"), &[message]);
    }
    fails_with("§message M { a: u8 }", &["no `protocol` block"]);
    fails_with(
        &format!("{UDP}protocol §\"q\" {{ }}{M}"),
        &["a second `protocol` block"],
    );
    let tcp = TCP.replace("message: M;", "message: M; §datagram: [M];");
    fails_with(&format!("{tcp}{M}"), &["`datagram` over a byte stream"]);
}

#[test]
fn a_frame_is_a_struct_or_message_of_whole_bytes() {
    fails_with(
        &format!(
            "{}struct M {{ a: u7 }}",
            UDP.replace("message: M", "message: §M")
        ),
        &["`M` is not always a whole number of bytes"],
    );
    fails_with(
        &format!("{}struct M {{ }}", UDP.replace("message: M", "message: §M")),
        &["`M` has no bytes"],
    );
    fails_with(
        &format!(
            "{}chain M {{ part {{ a: u7 }} }}",
            UDP.replace("message: M", "message: §M")
        ),
        &["`M` is a chain"],
    );
}

#[test]
fn over_tcp_the_end_of_a_message_comes_from_a_fixed_size_prefix() {
    let refused = [
        "message M { a: bytes }",
        "message M { presence(bits: 8) { 1 => a: u8 } }",
        "message M { k: u8, a: match k { 1 => u8, _ => u16 } }",
        // The length comes after something whose size varies.
        "message M { c: C, n: u8 @length_of(rest), a: bytes } chain C { part { x: u7 } part { y: u7 } }",
        "message M { n: u8 @count_of(a), a: [C] } chain C { part { x: u7 } part { y: u7 } }",
        "message M { n: u8 @length_of(a), a: bytes, m: u8 @length_of(b), b: bytes }",
    ];
    for declarations in refused {
        let block = TCP.replace("message: M", "message: §M");
        fails_with(
            &format!("{block}{declarations}"),
            &["cannot be found from a fixed-size prefix"],
        );
    }
    for declarations in [
        "message M { a: u8, b: [u16; 4] }",
        "message M { n: u8 @length_of(self), a: bytes }",
        "message M { h: H, a: bytes } struct H { x: u8, i: I } struct I { n: u16 @length_of(rest), y: u8 }",
        "message M { n: u8 @length_of(a), a: bytes, end: u8 }",
        "message M { n: u8 @length_of(a), m: u8 @length_of(b), a: bytes, b: bytes }",
        "message M { n: u8 @count_of(a), a: [u16] }",
        "message M { a: P, b: u8 } struct P { n: u8 @count_of(i), i: [u16] }",
        "message M { n: u8 @length_of(k..a), k: u8, a: match k { 1 => u8, _ => bytes } }",
    ] {
        let text = format!("{TCP}{declarations}");
        parse("t.awire", &text).unwrap_or_else(|e| panic!("{text}\n{e}"));
    }
}

#[test]
fn several_messages_in_a_datagram_each_have_an_end() {
    let block = UDP.replace("message: M;", "message: §M; datagram: [M];");
    fails_with(
        &format!("{block}message M {{ a: bytes }}"),
        &["a datagram of several `M` cannot be taken apart"],
    );
    let (block, _) = marked(&block);
    for body in [
        "n: u8 @length_of(self), a: bytes",
        "n: u8 @length_of(rest), a: bytes",
        "a: u8",
    ] {
        assert!(parse("t.awire", &format!("{block}message M {{ {body} }}")).is_ok());
    }
}

#[test]
fn the_pairing_field_is_in_both_types_once_and_marked() {
    let block = |pair: &str| {
        format!(
            "protocol \"p\" {{ endian: big; bits: msb_first; transport: udp; request: A; response: B; {pair} }}\n"
        )
    };
    let by = block("pair by §id;");
    let (plain, _) = marked(&by);
    fails_with(
        &format!("{by}message A {{ id: u8 @pairs }} message B {{ x: u8 }}"),
        &["`B` has no field `id`"],
    );
    fails_with(
        &format!("{plain}message A {{ id: u8 @pairs }} message B {{ §id: u8 }}"),
        &["is not marked (expected `@pairs` on this field)"],
    );
    fails_with(
        &format!("{by}message A {{ id: u8 @pairs }} message B {{ id: u16 @pairs }}"),
        &["`id` has different types in `A` and `B`"],
    );
    fails_with(
        &format!(
            "{by}message A {{ id: u8 @pairs }} message B {{ h: H, i: H }} struct H {{ id: u8 @pairs }}"
        ),
        &["`B` holds more than one field `id`"],
    );
    // An optional field may be missing in a message.
    fails_with(
        &format!(
            "{by}message A {{ id: u8 @pairs }} message B {{ h: [H; 1] }} struct H {{ id: u8 @pairs }}"
        ),
        &["`B` has no field `id`"],
    );
    fails_with(
        &format!(
            "{}message A {{ §id: u8 @pairs }} message B {{ x: u8 }}",
            block("")
        ),
        &["`@pairs` on a field the `protocol` block does not pair by"],
    );
}

#[test]
fn every_mistake_of_a_file_is_reported_in_one_pass() {
    fails_with(
        "protocol \"p\" { endian: big; bits: msb_first; transport: §carrier; message: M; }
message M {
    a: §u65,
    b u8,
    c: u8 @§unknown(1, two, of: a..b),
    d: §Missing,
}
struct S { x: u8 = 1 + , y: u8, §y: u8 }
struct §T { a: u8 @length_of(b), b: bytes, §c: bytes, §d: [u8] }
chain C { §part { a: u6 } }
"
        .replace("b u8", "b §u8")
        .replace("1 + ,", "1 + §,")
        .replace("§T", "T")
        .replace("b: bytes, §c", "b: bytes, c")
        .as_str(),
        &[
            "unknown value `carrier`",
            "the width of `u65`",
            "unexpected `u8` (expected `:`)",
            "unknown annotation `@unknown`",
            "unknown type `Missing`",
            "unexpected `,` (expected a number)",
            "declared twice",
            "comes after c",
            "this part has 6 bits",
        ],
    );
}

#[test]
fn a_missing_brace_does_not_hide_the_declarations_after_it() {
    fails_with(
        &format!("{UDP}struct A {{ x: u8,\n§message M {{ a: §Missing }}"),
        &[
            "unexpected `message` (expected `}`)",
            "unknown type `Missing`",
        ],
    );
}

#[test]
fn the_caret_stands_under_the_mistake() {
    let failure = parse("t.awire", &format!("{UDP}message M {{\n\ta:\tu65 }}")).expect_err("bad");
    let error = failure.errors().first().expect("an error");
    assert_eq!((error.line, error.column), (3, 5));
    assert_eq!(error.caret(), "\ta:\tu65 }\n\t  \t^");
    let long = format!("{UDP}message M {{ {} a: u65 }}", " ".repeat(5000));
    let failure = parse("t.awire", &long).expect_err("bad");
    let caret = failure.errors().first().expect("an error").caret();
    let (line, below) = caret.split_once('\n').expect("two lines");
    assert!(line.len() <= 160);
    assert!(
        line.get(below.len() - 1..)
            .is_some_and(|rest| rest.starts_with("u65"))
    );
}

#[test]
fn a_protocol_has_a_name_and_a_request() {
    let block = "endian: big; bits: msb_first; transport: udp;";
    fails_with(
        &format!("protocol §\" \" {{ {block} message: M; }}{M}"),
        &["the protocol has no name"],
    );
    fails_with(
        &format!("protocol §\"p\" {{ {block} response: M; }}{M}"),
        &["no `request`"],
    );
    fails_with(
        &format!("protocol §\"p\" {{ {block} datagram: [§M]; }}{M}"),
        &["does not say what is sent", "`datagram` without `message`"],
    );
}

#[test]
fn a_datagram_of_several_messages_holds_no_empty_ones() {
    let block = UDP.replace("message: M;", "message: §M; datagram: [M];");
    fails_with(
        &format!("{block}message M {{ a: [bytes(1)] }}"),
        &["cannot be taken apart"],
    );
}
