// Copyright (c) 2026 the Sarita project authors

//! The canonical printer: Swift's printer tests, and the cases where Swift's output did not parse back.

use sarita_arena::lang::{
    ArenaFile, Scenario, parse_environment, parse_file, parse_scenario, parse_suite,
    print_environment, print_file, print_scenario, print_suite,
};

fn parse(source: &str) -> Scenario {
    parse_scenario(source, "p.arena").unwrap_or_else(|e| panic!("{e}"))
}

/// Prints, parses back, checks equality and that printing again changes nothing; returns the text.
fn round_trip(source: &str) -> String {
    let ast = parse(source);
    let printed = print_scenario(&ast);
    let again = parse_scenario(&printed, "p.arena").unwrap_or_else(|e| panic!("{printed}\n{e}"));
    assert_eq!(again, ast, "{printed}");
    assert_eq!(print_scenario(&again), printed);
    printed
}

#[test]
fn a_scenario_prints_and_parses_back_identically() {
    let printed = round_trip(
        r#"scenario "RoundTripTest" {
            description: "Testing round trip serialization";
            topology {
                node Client: "client_role";
                node Server: "server_role" [codec: "json"];
                link Client <-> Server [latency: 10ms, dropRate: 0.05];
            }
            barrier "sync_done" requires [Client, Server] timeout 5s;
            rule PingServer "Client sends ping" agenda "Init" salience 10 {
                when Arena.Time == 0ms
                then
                    scene "PingPhase";
                    emit Client -> Server: "PING" payload { "seq": 1 };
                    arrive Client at "sync_done";
            }
            invariants { always not (Event.Type == "ERROR"); }
        }"#,
    );
    assert!(printed.starts_with(
        "scenario \"RoundTripTest\" {\n    description: \"Testing round trip serialization\";\n"
    ));
    assert!(printed.contains("        link Client <-> Server [latency: 10ms, loss: 0.05];\n"));
    assert!(printed.contains(
        "    rule PingServer \"Client sends ping\" agenda \"Init\" salience 10 {\n        when\n            (Arena.Time == 0ms)\n        then\n"
    ));
    assert!(printed.contains("        always not ((Event.Type == \"ERROR\"));\n"));
}

#[test]
fn faults_and_timelines_print_in_their_canonical_form() {
    let printed = round_trip(
        r#"scenario "ChaosAndTimeline" {
            topology { node Node1: "peer"; node Node2: "peer"; mock D[1..2]: "d.grl"; }
            timeline { tempo 50ms; storyline Node1: "..."; }
            rule InduceChaos "Fault trigger" {
                when Arena.Time >= 100ms
                then
                    chaos partition [Node1] from [Node2] for 500ms;
                    chaos drop on Node1 rate 0.25 for 1s;
                    chaos latency on Node2 delay 50ms for 2s;
                    chaos crash Node1 restart after 3s;
                    chaos heal all;
                    chaos reorder from D[*] window 50ms for 30s;
                    chaos status from D1 code 503 rate 0.2 for 10s;
                    chaos stall from D1 delay 2s for 10s;
                    chaos disconnect D2 for 20s;
                    chaos fault D2 code "JAM" for 45s;
                    share { "status": "healed" } to [Node1, Node2, *];
            }
        }"#,
    );
    for line in [
        "chaos partition [Node1] from [Node2] for 500ms;",
        "chaos drop on Node1 rate 0.25 for 1s;",
        "chaos latency on Node2 delay 50ms for 2s;",
        "chaos crash Node1 restart after 3s;",
        "chaos heal all;",
        "tempo 50ms;",
        "chaos reorder from D[*] window 50ms for 30s;",
        "chaos status from D1 code 503 rate 0.2 for 10s;",
        "share { \"status\": \"healed\" } to [Node1, Node2, *];",
    ] {
        assert!(printed.contains(line), "{line}\n{printed}");
    }
}

#[test]
fn expectations_and_mocks_print_back_unchanged() {
    let printed = round_trip(
        r#"scenario "S" {
            topology { node Hub: "x"; mock Dev[1..3]: "dev.grl" [initialState: "Off", facts: "dev.json", unhandledStatus: 503]; link Hub <-> Dev[*] [latency: 3ms]; }
            rule R { at 0ms then
                emit Hub -> Dev1: "POST" path "/a" headers { "k": "v" } as call;
                expect delivery Hub -> Dev[*]: POST "/a/{id}" where body.n > 1 then * -> Hub: "OK" within 2s;
                require no delivery Dev1 -> Hub: "BAD" atMost 0 within 1s else fail "never";
                expect response call within 3s { status == 200; body contains { "a": 1 }; };
                expect response call.body.id matches "^X";
                expect that Shared.Coordinator.x matches "y+";
            }
        }"#,
    );
    assert!(printed.contains(
        "mock Dev[1..3]: \"dev.grl\" [facts: \"dev.json\", initialState: \"Off\", unhandledStatus: 503];"
    ));
    assert!(printed.contains("link Hub <-> Dev[*] [latency: 3ms];"));
}

/// Inputs the Swift printer gets wrong: its output either does not parse or parses to something else.
#[test]
fn what_swift_printed_wrongly_now_round_trips() {
    // A field named like a keyword is printed `body.at` by Swift, which is a syntax error.
    assert!(
        round_trip(r#"rule R { when body["at"] == Event.Delivery["from"] then log "x"; }"#)
            .contains(r#"body["at"]"#)
    );
    // A real below 1e-17 printed as "0.0" (Swift formats with %.17f).
    assert!(
        round_trip("rule R { when x == 0.000000000000000000000000000001234 then log \"x\"; }")
            .contains("0.000000000000000000000000000001234")
    );
    // An empty agenda vanished (and came back as MAIN).
    round_trip(r#"rule R agenda "" { when true then log "x"; }"#);
    // An empty timeline vanished.
    round_trip(r#"scenario "S" { timeline { } }"#);
    // A description without a name vanished.
    round_trip(r#"scenario "" { description: "d"; }"#);
    // unhandledStatus "007" was printed bare and read back as 7; "-5" printed bare did not parse.
    round_trip(
        r#"topology { mock A: "a" [unhandledStatus: "007"]; mock B: "b" [unhandledStatus: "-5"]; }"#,
    );
    // Guards written `when true` are kept.
    round_trip(r#"rule R { at 5ms when true then log "x"; }"#);
}

#[test]
fn shared_paths_print_the_short_way() {
    let printed = round_trip(
        r#"rule R { when Shared["Coordinator"]["a b"][0].c-d >= -5 && !x is String then log "x"; }"#,
    );
    assert!(
        printed.contains(r#"((Shared.Coordinator["a b"][0].c-d >= -5) && not (x is string))"#),
        "{printed}"
    );
}

#[test]
fn environments_and_suites_print_and_parse_back() {
    let environment = parse_environment(
        r#"environment "local" {
            uut Shop { protocol: "http"; url: "http://127.0.0.1:3931"; timeout: 30s; env { PORT: "3931"; path: x; } logs: capture; }
            mock Device[*] { version: 5; ratio: 0.5; on: true; }
            tolerance: 200ms;
        }"#,
        "e.arena",
    )
    .expect("parses");
    assert_eq!(
        environment.components[0].properties["timeout"],
        "30000000us"
    );
    assert_eq!(environment.properties["tolerance"], "200000us");
    let printed = print_environment(&environment);
    assert_eq!(parse_environment(&printed, "e.arena"), Ok(environment));

    let suite = parse_suite(
        r#"suite "Shop" {
            environment: "envs/local.arena";
            scenarios: ["t1.arena", "t2.arena"];
            timeout: 6s; hookTimeout: 10s; retries: 2; seed: 42;
            beforeEach { http Shop: get "/health" payload { "a": 1 } expect 200; }
            afterAll { shell "echo done"; }
            beforeEach { shell "x"; }
            afterEach { }
        }"#,
        "s.arena",
    )
    .expect("parses");
    assert_eq!(
        suite
            .hooks(sarita_arena::lang::ast::HookPhase::BeforeEach)
            .len(),
        2
    );
    assert!(suite.has_shell_hooks());
    let printed = print_suite(&suite);
    assert_eq!(parse_suite(&printed, "s.arena"), Ok(suite.clone()));
    assert_eq!(print_file(&ArenaFile::Suite(suite)), printed);
    assert!(matches!(
        parse_file(&printed, "s.arena"),
        Ok(ArenaFile::Suite(_))
    ));
}

#[test]
fn environment_and_suite_files_refuse_anything_after_their_block() {
    assert!(parse_environment(r#"environment "e" { } rule R { }"#, "e").is_err());
    assert!(parse_suite(r#"suite "s" { } suite "t" { }"#, "s").is_err());
    assert!(parse_file(r#"suite "s" { } x"#, "s").is_err());
}
