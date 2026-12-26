// Copyright (c) 2026 the Sarita project authors

//! `protocol:` on the components of an environment: deciding what binds them, contradicting the other
//! properties, unknown, and naming a description (the registry itself: `test_protocol_registry.rs`; no `protocol:`, and
//! the old properties: `test_protocol_required.rs`).

// Some tests need a protocol; in builds without it their helpers and imports go unused.
#![cfg_attr(
    not(all(feature = "http", feature = "mqtt", feature = "adapter")),
    allow(unused_imports, dead_code)
)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use sarita_arena_live::env::{BoundPorts, LivePlan, resolve, resolve_uuts};
use sarita_arena_live::packs::{Registry, SearchPath, Source};
use sarita_arena_live::{EnvironmentFile, LiveError, ReservedPorts};

use common::{environment, plan, temp_dir, write};

const SCENARIO: &str = r#"scenario "S" {
    topology { node Service: "uut"; node Other: "peer"; mock Dev[1..2]: "d.grl"; }
}"#;

/// A description of protocol `name` in `dir/folder/protocol.awire`.
fn description(dir: &Path, folder: &str, name: &str) {
    let text = format!(
        "protocol \"{name}\" {{ endian: big; bits: msb_first; transport: udp; message: M; }}\nmessage M {{ x: u8 }}\n"
    );
    write(dir, &format!("{folder}/protocol.awire"), &text);
}

/// Binds `components` to [`SCENARIO`], in the folder `dir`.
fn bind(dir: &Path, components: &str) -> Result<LivePlan, LiveError> {
    let plan = plan(dir, SCENARIO);
    let env = environment(dir, &format!("environment \"e\" {{ {components} }}"));
    resolve(&env, &plan, &BTreeMap::new(), &BoundPorts::default())
}

/// Why `components` are refused, at the first `protocol:`.
fn refusal(dir: &Path, components: &str) -> String {
    let error = bind(dir, components).expect_err(components);
    let text = error.to_string();
    let column = components.find("protocol:").expect("a protocol") + 19;
    text.strip_prefix(&format!("env.arena:1:{column}: "))
        .unwrap_or_else(|| panic!("no place in: {text}"))
        .to_owned()
}

fn registry(path: &SearchPath) -> Registry {
    let mut registry = Registry::built_in();
    registry.add_descriptions(path).unwrap();
    registry
}

#[test]
fn two_packs_of_one_name_are_refused_naming_both_folders() {
    let dir = temp_dir("packs-twice");
    description(&dir, "Protocols/a", "same");
    description(&dir, "Protocols/b", "same");
    description(&dir, "Protocols/c", "mqtt");
    let registry = registry(&SearchPath::new(&[], None, Some(&dir)));
    let (a, b, c) = (
        dir.join("Protocols/a"),
        dir.join("Protocols/b"),
        dir.join("Protocols/c"),
    );
    let twice = format!(
        "two protocol packs are called 'same': {} and {}",
        a.display(),
        b.display()
    );
    assert_eq!(registry.find("same").unwrap_err(), twice);
    let clashes = registry.clashes();
    assert_eq!(clashes.len(), 2, "{clashes:?}");
    assert_eq!(clashes[0], twice);
    assert!(clashes[1].contains("'mqtt'"), "{clashes:?}");
    assert!(clashes[1].contains(&c.display().to_string()), "{clashes:?}");
    let uut = r#"uut Service { url: "http://127.0.0.1:9"; protocol: "same"; }"#;
    assert_eq!(refusal(&dir, uut), format!("uut Service: {twice}"));
}

#[test]
fn a_description_with_mistakes_keeps_its_name_or_goes_by_its_folder() {
    let dir = temp_dir("packs-invalid");
    let broken = "protocol \"named\" { endian: big; bits: msb_first; transport: udp; message: M; }\nmessage M { x: u65 }\n";
    write(&dir, "Protocols/folder/protocol.awire", broken);
    write(&dir, "Protocols/nameless/protocol.awire", "struct {");
    let registry = registry(&SearchPath::new(&[], None, Some(&dir)));
    for name in ["named", "nameless"] {
        let pack = registry.find(name).unwrap().unwrap();
        let Source::Description { checked, .. } = &pack.source else {
            panic!("{name} is a description");
        };
        assert!(checked.is_err(), "{name}");
    }
    let uut = r#"uut Service { url: "http://127.0.0.1:9"; protocol: "named"; }"#;
    let file = dir.join("Protocols/folder/protocol.awire");
    let file = file.display();
    assert_eq!(
        refusal(&dir, uut),
        format!(
            "uut Service: the description of protocol 'named' cannot be used:
❌ {file}:2:16: the width of `u65` is out of range (expected 1 to 64 bits)
   message M {{ x: u65 }}
                  ^
1 mistake in '{file}'"
        )
    );
}

#[test]
fn a_description_is_found_beside_the_environment_and_in_the_folders_given() {
    let dir = temp_dir("packs-described");
    description(&dir, "Protocols/a", "described");
    description(&dir, "elsewhere/b", "farther");
    let components = r#"mock Dev[*] { listen: "127.0.0.1:0"; protocol: "described"; }"#;
    let text = refusal(&dir, components);
    assert!(
        text.starts_with("mock Dev[*]: protocol 'described' is described in '"),
        "{text}"
    );
    assert!(
        text.ends_with("with a `listen` of its own (`mock Dev1 { … }`)"),
        "{text}"
    );
    // Also in a suite, before a listener is bound or a process started.
    let mut env = environment(
        &dir,
        r#"environment "e" { mock Dev[*] { listen: "127.0.0.1:0"; protocol: "farther"; } }"#,
    );
    let refused = |env: &EnvironmentFile| {
        let bound = ReservedPorts::reserve(env).unwrap_err();
        let uuts = resolve_uuts(env, &BTreeMap::new(), &BoundPorts::default()).unwrap_err();
        assert_eq!(bound, uuts);
        bound.to_string()
    };
    assert!(refused(&env).contains("no protocol pack is called 'farther' (known: "));
    env.protocols = vec![dir.join("elsewhere")];
    assert!(refused(&env).contains("its instances cannot share one address"));
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt", feature = "adapter"))]
fn the_protocol_decides_what_carries_a_node() {
    let dir = temp_dir("packs-decide");
    let live = |components: &str| bind(&dir, components).unwrap();
    let http = live(r#"mock Dev[*] { protocol: "http"; listen: "127.0.0.1:0"; }"#);
    assert_eq!((http.listeners.len(), http.mqtt.len()), (1, 0));
    let mqtt = live(r#"mock Dev[*] { protocol: "mqtt"; url: "mqtt://127.0.0.1"; }"#);
    assert_eq!((mqtt.listeners.len(), mqtt.mqtt.len()), (0, 2));
    let proxy =
        r#"proxy Other { protocol: "http"; listen: "127.0.0.1:0"; upstream: "http://h:9"; }"#;
    assert_eq!(live(proxy).proxied["Other"], "http://h:9");
    let uut = live(r#"uut Service { protocol: "http"; url: "http://h:9"; }"#);
    assert_eq!(uut.base_urls()["Service"], "http://h:9");
    let behind = live(
        r#"adapter Link { start: "a"; } uut Service { protocol: "Link"; } mock Dev[*] { protocol: "Link"; }"#,
    );
    let nodes: Vec<&str> = behind.adapters[0]
        .nodes
        .iter()
        .map(|n| n.name.as_str())
        .collect();
    assert_eq!(nodes, ["Service", "Dev1", "Dev2"]);
    assert_eq!(behind.uuts[0].via.as_deref(), Some("Link"));
    assert!(behind.base_urls().is_empty() && behind.listeners.is_empty());
    // A component that only documents is not bound to the adapter it happens to name.
    let documented = live(r#"adapter Link { start: "a"; } broker Bus { protocol: "Link"; }"#);
    assert!(documented.adapters.is_empty());
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt", feature = "adapter"))]
fn a_protocol_that_contradicts_the_other_properties_is_refused_saying_why() {
    let dir = temp_dir("packs-contradict");
    for (components, expected) in [
        (
            r#"mock Dev[*] { listen: "127.0.0.1:0"; protocol: "mqtt"; }"#,
            "mock Dev[*]: `protocol: \"mqtt\"` contradicts `listen`, which binds a mock to HTTP (MQTT is bound with `url`)",
        ),
        (
            r#"mock Dev[*] { url: "mqtt://127.0.0.1:1883"; protocol: "http"; }"#,
            "mock Dev[*]: `protocol: \"http\"` contradicts `url`, which binds a mock to MQTT (HTTP is bound with `listen`)",
        ),
        (
            r#"uut Service { url: "http://127.0.0.1:9"; protocol: "mqtt"; }"#,
            "uut Service: `protocol: \"mqtt\"` is not for a `uut`: the built-in MQTT carries only `mock`",
        ),
        (
            r#"proxy Other { listen: "127.0.0.1:0"; upstream: "http://x"; protocol: "mqtt"; }"#,
            "proxy Other: `protocol: \"mqtt\"` is not for a `proxy`: the built-in MQTT carries only `mock`",
        ),
        (
            r#"uut Service { url: "http://127.0.0.1:9"; protocol: "Link"; } adapter Link { start: "a"; }"#,
            "uut Service: `protocol: \"Link\"` and `url` both bind the node; a node has exactly one binding",
        ),
        (
            r#"proxy Other { protocol: "Link"; } adapter Link { start: "a"; }"#,
            "proxy Other: `protocol: \"Link\"` names an adapter, which carries only a `mock` or a `uut`",
        ),
    ] {
        assert_eq!(refusal(&dir, components), expected);
    }
    // A missing address is the component's.
    for (components, expected) in [
        (r#"mock Dev[*] { protocol: "mqtt"; }"#, "Dev[*] needs 'url'"),
        (
            r#"mock Dev[*] { protocol: "http"; }"#,
            "Dev[*] needs 'listen'",
        ),
        (
            r#"uut Service { protocol: "http"; }"#,
            "Service needs 'url'",
        ),
    ] {
        let text = bind(&dir, components).unwrap_err().to_string();
        assert_eq!(text, format!("env.arena:1:19: {expected}"));
    }
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt"))]
fn an_unknown_protocol_names_the_known_ones_and_the_folders() {
    let dir = temp_dir("packs-unknown");
    description(&dir, "Protocols/a", "described");
    let text = refusal(
        &dir,
        r#"mock Dev[*] { listen: "127.0.0.1:0"; protocol: "htpp"; }"#,
    );
    assert!(
        text.starts_with(
            "mock Dev[*]: no protocol pack is called 'htpp' (known: http, mqtt, described; looked in: "
        ),
        "{text}"
    );
    let beside = dir.join("Protocols").display().to_string();
    assert!(text.contains(&beside), "{text}");
}

#[test]
#[cfg(all(feature = "http", feature = "mqtt"))]
fn components_that_only_document_may_say_anything() {
    let dir = temp_dir("packs-documents");
    let components =
        r#"real Database { protocol: "postgres"; } broker Bus { protocol: "mqtt 5"; }"#;
    bind(&dir, components).unwrap();
    // And a built-in or absent protocol reads no folder: a broken one beside the environment changes nothing.
    write(&dir, "Protocols/x/protocol.awire", "struct {");
    bind(
        &dir,
        r#"uut Service { url: "http://127.0.0.1:9"; protocol: "http"; }"#,
    )
    .unwrap();
}
