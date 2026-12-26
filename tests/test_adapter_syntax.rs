// Copyright (c) 2026 the Sarita project authors

//! Environment syntax for protocol adapters (Rust tool only; the Swift tool rejects it): `adapter` blocks,
//! nodes bound to them and typed `config { … }` blocks, printed and parsed back to the same tree.

use sarita_arena::lang::ast::ComponentKind;
use sarita_arena::lang::{parse_environment, print_environment};
use sarita_arena::value::Value;

const ENV: &str = r#"environment "plant" {
    adapter Opc { start: "opcua-adapter --verbose"; startTimeout: 2s; env { LEVEL: "debug"; } }
    adapter Remote { connect: "tls://10.0.4.7:7400"; token: "${ADAPTER_TOKEN}"; }
    mock Plc[*] { protocol: "Opc"; config { endpoint: "opc.tcp://0.0.0.0:4840"; port: 4840; offset: -3; gain: 1.5; dry: true; every: 250ms; mode: fast; } }
    uut Line { protocol: "Remote"; reset: true; config { device: "line-3"; } }
}"#;

#[test]
fn adapter_blocks_bound_nodes_and_typed_config_parse() {
    let env = parse_environment(ENV, "e.arena").unwrap();
    let opc = &env.components[0];
    assert_eq!(opc.kind, ComponentKind::Adapter);
    assert_eq!(opc.name.name(), "Opc");
    assert_eq!(
        opc.properties.get("start").map(String::as_str),
        Some("opcua-adapter --verbose")
    );
    assert_eq!(
        opc.properties.get("startTimeout").map(String::as_str),
        Some("2000000us")
    );
    assert_eq!(opc.env.get("LEVEL").map(String::as_str), Some("debug"));
    assert_eq!(opc.config, None);
    let plc = &env.components[2];
    assert_eq!(
        plc.properties.get("protocol").map(String::as_str),
        Some("Opc")
    );
    // Where it is written, and the component's own place for what is not.
    let at = |property: &str| (plc.place(property).line, plc.place(property).column);
    assert_eq!(at("protocol"), (4, 19));
    assert_eq!(at("listen"), (4, 5));
    let config = plc.config.as_ref().unwrap();
    assert_eq!(
        config.get("endpoint"),
        Some(&Value::String("opc.tcp://0.0.0.0:4840".into()))
    );
    assert_eq!(config.get("port"), Some(&Value::Integer(4840)));
    assert_eq!(config.get("offset"), Some(&Value::Integer(-3)));
    assert_eq!(config.get("gain"), Some(&Value::Real(1.5)));
    assert_eq!(config.get("dry"), Some(&Value::Boolean(true)));
    assert_eq!(config.get("every"), Some(&Value::String("250ms".into())));
    assert_eq!(config.get("mode"), Some(&Value::String("fast".into())));
    assert_eq!(
        env.components[3]
            .properties
            .get("reset")
            .map(String::as_str),
        Some("true")
    );
}

#[test]
fn adapter_environments_print_and_parse_back_to_the_same_tree() {
    let env = parse_environment(ENV, "e.arena").unwrap();
    let printed = print_environment(&env);
    assert!(printed.contains("adapter Opc {"), "{printed}");
    assert!(printed.contains("config { dry: true; endpoint: \"opc.tcp://0.0.0.0:4840\"; every: \"250ms\"; gain: 1.5; mode: \"fast\"; offset: -3; port: 4840; }"), "{printed}");
    assert_eq!(parse_environment(&printed, "e.arena"), Ok(env));
}

#[test]
fn a_config_value_must_be_a_literal() {
    let error = parse_environment(
        r#"environment "e" { mock M { protocol: "A"; config { x: [1]; } } }"#,
        "e.arena",
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("a value (string, number, boolean, duration or word)"),
        "{error}"
    );
    let error = parse_environment(
        r#"environment "e" { mock M { config { x: -"a"; } } }"#,
        "e.arena",
    )
    .unwrap_err();
    assert!(error.to_string().contains("e.arena:1:"), "{error}");
}

#[test]
fn an_unknown_component_kind_names_adapter_among_the_kinds() {
    let error = parse_environment(r#"environment "e" { widget W { } }"#, "e.arena").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("component kind (uut, mock, real, proxy, broker, adapter)"),
        "{error}"
    );
}
