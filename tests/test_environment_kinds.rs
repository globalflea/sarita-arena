// Copyright (c) 2026 the Sarita project authors

//! Every component kind the environment parser names in its error message is accepted: `real` is
//! a keyword of the scenario language (a type name after `is`), and was refused as a component kind although the
//! message listed it.

use sarita_arena::lang::ast::ComponentKind;
use sarita_arena::lang::{parse_environment, print_environment};

#[test]
fn every_kind_the_message_lists_is_accepted_and_prints_back() {
    let text = r#"environment "all" {
    uut Service { protocol: "http"; url: "http://127.0.0.1:3000"; }
    mock Peer { protocol: "http"; listen: "127.0.0.1:0"; }
    real Database { url: "postgres://127.0.0.1:5432/test"; }
    proxy Gateway { protocol: "http"; listen: "127.0.0.1:0"; upstream: "http://127.0.0.1:8080"; }
    broker Bus { url: "mqtt://127.0.0.1:1883"; }
    adapter Link { start: "an-adapter"; }
}"#;
    let env = parse_environment(text, "e.arena").unwrap();
    let kinds: Vec<ComponentKind> = env.components.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, ComponentKind::ALL.to_vec());
    let database = &env.components[2];
    assert_eq!(database.name.name(), "Database");
    assert_eq!(
        database.properties.get("url").map(String::as_str),
        Some("postgres://127.0.0.1:5432/test")
    );
    assert_eq!(database.location.line, 4);
    let printed = print_environment(&env);
    assert!(printed.contains("real Database {"), "{printed}");
    assert_eq!(parse_environment(&printed, "p.arena").unwrap(), env);
}

#[test]
fn the_kinds_in_the_refusal_message_are_exactly_the_accepted_ones() {
    let error = parse_environment(r#"environment "e" { widget W { } }"#, "e.arena").unwrap_err();
    let names: Vec<&str> = ComponentKind::ALL.iter().map(|k| k.as_str()).collect();
    let listed = format!("component kind ({})", names.join(", "));
    assert!(error.to_string().contains(&listed), "{error}");
    for kind in names {
        let text = format!(r#"environment "e" {{ {kind} N {{ }} }}"#);
        assert!(parse_environment(&text, "e.arena").is_ok(), "{kind}");
    }
}

#[test]
fn real_as_a_member_name_is_still_a_word() {
    let env = parse_environment(
        r#"environment "e" { uut S { protocol: "http"; url: "http://x"; real: "yes"; } }"#,
        "e.arena",
    )
    .unwrap();
    let service = &env.components[0];
    assert_eq!(
        service.properties.get("real").map(String::as_str),
        Some("yes")
    );
}
