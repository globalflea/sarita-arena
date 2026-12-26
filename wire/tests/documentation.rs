// Copyright (c) 2026 the Sarita project authors

//! Comments: ordinary ones are skipped, documentation comments go to the declaration or field after them.

mod common;

use common::{UDP, fails, field, valid};
use sarita_arena_wire::parse;

#[test]
fn documentation_goes_to_the_declaration_or_field_after_it() {
    let text = format!(
        "/// The protocol.\n{UDP}\
        /** A message.\n * With two lines.\n */\nmessage M {{\n\
        /// The state.\n/// In words.\nstate: u8 enum {{\n/// Nothing happens.\nidle = 0 }},\n\
        presence(bits: 8) {{\n/// Before the slot.\n1 => a: u8, 2 =>\n/// Before the name.\nb: u8 }}\n\
        /** Flags. */ c: C }}\n\
        /// A chain.\nchain C {{ part {{\n/// Seven bits.\nx: u7 }} }}\n\
        /// An encoding.\nencoding E {{ 1 => 'a' }}\n"
    );
    let protocol = parse("t.awire", &text).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(protocol.documentation.as_deref(), Some("The protocol."));
    let of_type = |name| {
        protocol
            .type_named(name)
            .and_then(|t| t.documentation.clone())
    };
    assert_eq!(of_type("M").as_deref(), Some("A message.\nWith two lines."));
    assert_eq!(of_type("C").as_deref(), Some("A chain."));
    let of = |ty, name| field(&protocol, ty, name).documentation;
    assert_eq!(of("M", "state").as_deref(), Some("The state.\nIn words."));
    assert_eq!(of("M", "a").as_deref(), Some("Before the slot."));
    assert_eq!(of("M", "b").as_deref(), Some("Before the name."));
    assert_eq!(of("M", "c").as_deref(), Some("Flags."));
    assert_eq!(of("C", "x").as_deref(), Some("Seven bits."));
    let idle = field(&protocol, "M", "state").enumeration;
    let idle = idle.first().and_then(|v| v.documentation.as_deref());
    assert_eq!(idle, Some("Nothing happens."));
    let encoding = protocol.encodings.first();
    let encoding = encoding.and_then(|e| e.documentation.as_deref());
    assert_eq!(encoding, Some("An encoding."));
}

#[test]
fn ordinary_comments_and_markers_of_other_lengths_document_nothing() {
    let protocol = valid(
        "message M {\n// one\na: u8, /// after something else on its line\nb: u8,\n//// four\nc: u8,\n\
        /* block */ d: u8, /**/ e: u8, /*** three */ f: u8,\n\
        /// farther\n\n/// nearer\ng: u8,\n/// for nothing\n}",
    );
    for name in ["a", "b", "c", "d", "e", "f"] {
        assert_eq!(field(&protocol, "M", name).documentation, None, "{name}");
    }
    let nearer = field(&protocol, "M", "g").documentation;
    assert_eq!(nearer.as_deref(), Some("nearer"));
}

#[test]
fn an_open_comment_is_an_error_where_it_starts() {
    fails("message M { a: u8 }\n§/* and so on", "unterminated comment");
}

#[test]
fn block_comments_lose_their_decoration_and_shared_indentation() {
    for (comment, expected) in [
        ("/** One.\n *\n *  Two.\n */", "One.\n\nTwo."),
        ("/**\n * One.\n\n * Two.\n */", "One.\n\nTwo."),
        (
            "/**\n    One.\n\n      Two.\n    Three. */",
            "One.\n\n  Two.\nThree.",
        ),
        ("/**\n\t One.\n\t\tTwo.\n*/", " One.\n\tTwo."),
        (
            "/** **bold**\n  **not** a decoration */",
            "**bold**\n**not** a decoration",
        ),
        ("/** */", ""),
    ] {
        let protocol = valid(&format!("{comment}\nmessage M {{ a: u8 }}"));
        let found = protocol
            .type_named("M")
            .and_then(|t| t.documentation.clone());
        assert_eq!(found.as_deref(), Some(expected), "{comment}");
    }
}
