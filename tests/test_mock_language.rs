// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `MockLanguageTests` (the parts beyond the parser tests): template links, instance names in
//! the plan, paths made absolute by the import resolver.

mod common;

use std::path::Path;

use common::bench::Bench;
use sarita_arena::VirtualTime;
use sarita_arena::lang::ImportResolver;

const FLEET: &str = r#"scenario "S" {
    topology {
        node Hub: "uut";
        mock Dev[1..3]: "dev.grl" [initialState: "Off", facts: "dev.json", unhandledStatus: 503];
        mock Ctl: "ctl.grl";
        link Hub <-> Dev[*] [latency: 3ms];
        link Hub <-> Ctl;
    }
}"#;

#[test]
fn a_template_link_gives_every_instance_the_link_and_other_pairs_the_default() {
    let bench = Bench::new();
    bench.write("dev.grl", "");
    bench.write("ctl.grl", "");
    bench.write("dev.json", "{}");
    let plan = bench.plan(FLEET);
    let latency = |a: &str, b: &str| plan.links.properties(&plan.mocks, a, b).base_latency;
    let three = VirtualTime::from_ticks(3_000_000);
    let one = VirtualTime::from_ticks(1_000_000);
    for device in ["Dev1", "Dev2", "Dev3"] {
        assert_eq!(latency("Hub", device), three);
        assert_eq!(latency(device, "Hub"), three);
    }
    assert_eq!(
        latency("Hub", "Ctl"),
        VirtualTime::ZERO,
        "declared without a latency"
    );
    assert_eq!(latency("Hub", "Dev4"), one, "not an instance");
    let names: Vec<&str> = plan.mocks.instances.keys().map(String::as_str).collect();
    assert_eq!(names, ["Ctl", "Dev1", "Dev2", "Dev3"]);
    assert!(plan.node_names.contains("Dev2"));
    assert_eq!(plan.mocks.instances["Dev3"].index, 3);
    assert!(
        plan.mocks.load_errors.is_empty(),
        "{:?}",
        plan.mocks.load_errors
    );
}

#[test]
fn the_import_resolver_makes_mock_paths_absolute_relative_to_the_declaring_file() {
    // No trailing slash on purpose: the last folder must not be lost.
    let scenario = ImportResolver::new(vec![])
        .resolve_source(FLEET, "fleet.arena", Path::new("/opt/arena-scenarios"))
        .expect("resolve");
    let dev = &scenario.topology.mocks[0];
    assert_eq!(dev.source, "/opt/arena-scenarios/dev.grl");
    assert_eq!(dev.facts_file(), Some("/opt/arena-scenarios/dev.json"));
}
