// Copyright (c) 2026 the Sarita project authors

//! Adapter links over a Unix domain socket to the echo adapter (`adapters/test-adapters`): requests both ways,
//! events, log lines in the trace, several nodes on one adapter, two adapters in one run, HTTP and adapter nodes
//! together. Every run must leave no process or socket folder behind.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use adapters::{has_frame, program, try_run};
use common::{environment, failures, millis, plan, temp_dir, write};

/// A mock template whose instances answer `POST` with 201 and what they got.
const DEV: &str = r#"rule Answer { when request.method == "POST" then
    Respond(201, { "got": request.body.n, "by": self.id }); Complete(); }"#;

fn echo() -> String {
    program("echo-adapter").display().to_string()
}

#[test]
fn requests_go_both_ways_and_events_reach_mocks_through_a_local_adapter() {
    let dir = temp_dir("adapter-both-ways");
    let rules = write(&dir, "dev.grl", DEV);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Both ways" {{
    topology {{ node Tester: "client"; node Line: "uut"; mock Dev[1..2]: "{}"; }}
    rule Go agenda "Init" {{ at 0ms then
        emit Tester -> Line: "POST" path "/jobs?x=1" headers {{ "x-job": "J1" }} payload {{ "n": 7 }} as job;
        expect response job within 2s {{ status == 200; body.body.n == 7; body["method"] == "POST"; body["path"] == "/jobs?x=1"; body["node"] == "Line"; body["headers"]["x-job"] == "J1"; }};
        expect delivery Line -> Dev[*]: "Tick" times 4 within 2s;
        expect delivery Line -> Dev2: POST "/echo" where body.n == 1 times 1 within 2s;
    }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Echo {{ start: "{}"; }}
    uut Line {{ protocol: "Echo"; }}
    mock Dev[*] {{ protocol: "Echo"; config {{ events: 2; requests: 1; every: 50; startAfter: "deliver"; }} }}
}}"#,
            echo()
        ),
    );
    let ran = try_run(&plan, &env, millis(1500));
    let outcome = ran.outcome();
    assert!(
        outcome.report.is_success,
        "{:?}\n{}",
        failures(outcome),
        ran.said.join("\n")
    );
    assert!(
        has_frame(&ran, "UUT_LOG", "listening on"),
        "the adapter's own output is in the trace"
    );
    assert!(
        has_frame(&ran, "UUT_LOG", "reply 2 201"),
        "the mock's answer went back to the adapter"
    );
    assert!(
        ran.said
            .iter()
            .any(|l| l.contains("Adapter:         Echo (echo-adapter")),
        "{:?}",
        ran.said
    );
    ran.left_nothing();
}

#[test]
#[cfg(feature = "http")]
fn two_adapters_and_http_nodes_share_one_run() {
    let dir = temp_dir("adapter-two");
    let rules = write(&dir, "dev.grl", DEV);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Two adapters" {{
    topology {{ node Tester: "client"; node Line: "uut"; node Web: "uut"; mock Dev[1..2]: "{}"; mock Pay: "{}"; }}
    rule Go agenda "Init" {{ at 0ms then
        emit Tester -> Line: "PUT" path "/a" payload {{ "n": 1 }} as a;
        emit Tester -> Web: "GET" path "/b" as b;
        expect response a within 2s {{ status == 202; body.body.n == 1; }};
        expect response b within 2s {{ status == 599; }};
        expect delivery Web -> Dev[*]: "Tick" times 2 within 2s;
    }}
}}"#,
            rules.display(),
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Mocks {{ start: "{0}"; }}
    adapter Reals {{ start: "{0} --without BINARY"; }}
    uut Web {{ protocol: "http"; url: "http://127.0.0.1:1"; }}
    uut Line {{ protocol: "Reals"; config {{ status: 202; }} }}
    mock Dev[*] {{ protocol: "Mocks"; config {{ events: 1; every: 300; }} }}
    mock Pay {{ protocol: "http"; listen: "127.0.0.1:0"; }}
}}"#,
            echo()
        ),
    );
    let ran = try_run(&plan, &env, millis(1200));
    let outcome = ran.outcome();
    assert!(
        outcome.report.is_success,
        "{:?}\n{}",
        failures(outcome),
        ran.said.join("\n")
    );
    assert_eq!(
        ran.said.iter().filter(|l| l.contains("Adapter:")).count(),
        2,
        "{:?}",
        ran.said
    );
    assert!(
        ran.said.iter().any(|l| l.contains("Mock listener:")),
        "{:?}",
        ran.said
    );
    assert_eq!(ran.adapter_pids().len(), 2);
    ran.left_nothing();
}

#[test]
fn binary_bodies_cross_as_bytes_only_to_an_adapter_that_declared_binary() {
    for (flags, as_bytes) in [("", true), (" --without BINARY", false)] {
        let dir = temp_dir("adapter-binary");
        let plan = plan(
            &dir,
            r#"scenario "Bytes" {
    topology { node Tester: "client"; node Line: "uut"; }
    rule Go agenda "Init" { at 0ms then
        emit Tester -> Line: "POST" path "/raw" payload { "encoding": "base64", "data": "AAEC/w==" } as raw;
        expect response raw within 2s { status == 200; body.body.encoding == "base64"; body.body.data == "AAEC/w=="; };
    }
}"#,
        );
        let env = environment(
            &dir,
            &format!(
                r#"environment "t" {{ adapter Echo {{ start: "{}{flags}"; }} uut Line {{ protocol: "Echo"; }} }}"#,
                echo()
            ),
        );
        let ran = try_run(&plan, &env, millis(800));
        let outcome = ran.outcome();
        assert!(
            outcome.report.is_success,
            "{flags}: {:?}",
            failures(outcome)
        );
        assert_eq!(
            has_frame(&ran, "UUT_LOG", "binary body of 4 bytes for Line"),
            as_bytes,
            "{flags}"
        );
        ran.left_nothing();
    }
}

#[test]
fn a_node_url_behind_an_adapter_is_its_first_address_from_ready() {
    let dir = temp_dir("adapter-url");
    let plan = plan(
        &dir,
        r#"scenario "Url" { topology { node Line: "uut"; node Panel: "uut"; } rule Go { at 300ms then expect that 1 == 1; } }"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{
    adapter Echo {{ start: "{}"; }}
    uut Line {{ protocol: "Echo"; }}
    uut Panel {{ protocol: "http"; url: "http://127.0.0.1:1"; start: "/bin/echo line is at ${{Line.url}}"; logs: capture; }}
}}"#,
            echo()
        ),
    );
    let ran = try_run(&plan, &env, millis(500));
    assert!(
        ran.outcome().report.is_success,
        "{:?}",
        failures(ran.outcome())
    );
    assert!(
        has_frame(&ran, "UUT_LOG", "line is at echo://Line"),
        "{:?}",
        ran.frames("UUT_LOG")
    );
    ran.left_nothing();
}
