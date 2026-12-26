// Copyright (c) 2026 the Sarita project authors

//! Contracts on mocks during a run, and operation coverage (Swift `MockContractTests`, the contract parts of
//! `CoverageTests`).

mod common;

use std::collections::BTreeMap;

use common::bench::Bench;
use common::runs::{ms, of_type};
use sarita_arena::report::FailureKind;

const GATEWAY: &str = r#"openapi: 3.1.0
info: { title: Gateway, version: "1" }
paths:
  /devices/{id}/store:
    post:
      requestBody:
        content:
          application/json:
            schema: { type: object, required: [id, bay], properties: { id: { type: string }, bay: { type: integer } } }
      responses:
        "202":
          description: accepted
          content:
            application/json:
              schema: { type: object, required: [job], properties: { job: { type: string } } }
  /devices/{id}:
    get:
      responses: { "200": { description: ok } }
"#;

fn contract_messages(outcome: &sarita_arena::run::RunOutcome) -> Vec<String> {
    let mut messages: Vec<String> = outcome
        .report
        .failures
        .iter()
        .filter(|f| f.kind == FailureKind::Contract)
        .map(|f| f.message.clone())
        .collect();
    messages.sort();
    messages
}

#[test]
fn requests_statuses_and_bodies_are_checked_and_a_violation_is_a_contract_failure_at_the_declaration()
 {
    let bench = Bench::new();
    bench.write("gw.yaml", GATEWAY);
    bench.write(
        "gw.grl",
        r#"rule Fail salience 10 { when request.method == "POST" && request.body.bay == 99 then Respond(500, { "error": "x" }, 0); Complete(); }
rule Wrong salience 10 { when request.method == "POST" && request.body.bay == 98 then Respond(202, { "job": 7 }, 0); Complete(); }
rule Store { when request.method == "POST" then Respond(202, { "job": request.body.id }, 0); Complete(); }
rule Get { when request.method == "GET" then Respond(200, { "state": "Idle" }, 0); Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" {
    topology { node Hub: "uut"; mock D: "gw.grl" [contract: "gw.yaml"]; }
    rule Go { at 10ms then
        emit Hub -> D: "POST" path "/devices/1/store" payload { "id": "J1", "bay": 1 };
        emit Hub -> D: "POST" path "/devices/2/store" payload { "id": "J2" };
        emit Hub -> D: "POST" path "/devices/3/store" payload { "id": "J3", "bay": 98 };
        emit Hub -> D: "POST" path "/devices/4/store" payload { "id": "J4", "bay": 99 };
        emit Hub -> D: "GET" path "/devices/4";
        emit Hub -> D: "DELETE" path "/devices/5";
    }
}"#,
        42,
        ms(1000),
    );
    assert_eq!(
        contract_messages(&outcome),
        [
            "D: DELETE /devices/5 is not in its contract (Gateway)",
            "D: POST /devices/2/store request: (body) must have required property 'bay'",
            "D: POST /devices/3/store response 202: /job must be string",
            "D: POST /devices/4/store answered 500, a status its contract does not document",
        ]
    );
    let contract: Vec<_> = outcome
        .report
        .failures
        .iter()
        .filter(|f| f.kind == FailureKind::Contract)
        .collect();
    assert!(
        contract
            .iter()
            .all(|f| f.location.as_ref().map(|l| l.line) == Some(2))
    );
    assert!(contract.iter().all(|f| f.frames.len() == 2));
    assert_eq!(of_type(&outcome.frames, "CONTRACT_VIOLATION").len(), 4);
}

#[test]
fn an_asyncapi_contract_checks_the_messages_a_mock_sends() {
    let bench = Bench::new();
    bench.write(
        "events.yaml",
        r##"asyncapi: 3.0.0
info: { title: Device events }
channels:
  evt:
    address: "arena/{name}/evt"
    messages:
      done: { name: JOB_DONE, payload: { type: object, required: [job], properties: { job: { type: string } } } }
operations:
  done:
    action: send
    channel: { $ref: "#/channels/evt" }
    messages: [{ $ref: "#/channels/evt/messages/done" }]
"##,
    );
    bench.write(
        "c.grl",
        r#"rule Go { when event.type == "GO" then Send("Hub", "JOB_DONE", { "job": event.data.n }); Send("Hub", "HEARTBEAT", {}); Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" { topology { node Hub: "uut"; mock C: "c.grl" [contract: "events.yaml"]; }
    rule Go { at 10ms then emit Hub -> C: "GO" payload { "n": "J1" }; emit Hub -> C: "GO" payload { "n": 5 }; } }"#,
        42,
        ms(1000),
    );
    assert_eq!(
        contract_messages(&outcome),
        [
            "C: JOB_DONE message: /job must be string",
            "C: sends HEARTBEAT, a message its contract (Device events) does not describe",
            "C: sends HEARTBEAT, a message its contract (Device events) does not describe",
        ]
    );
}

#[test]
fn a_contract_file_that_cannot_be_read_fails_the_mock_at_load_time() {
    let bench = Bench::new();
    bench.write(
        "gw.grl",
        r#"rule R { when start == true then Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" { topology { node Hub: "uut"; mock D: "gw.grl" [contract: "nowhere.yaml"]; } }"#,
        42,
        ms(100),
    );
    assert!(
        outcome
            .report
            .failures
            .iter()
            .any(|f| f.message.contains("contract") && f.message.contains("nowhere.yaml"))
    );
}

#[test]
fn coverage_counts_rules_states_transitions_unhandled_inputs_and_contract_operations() {
    let bench = Bench::new();
    bench.write("gw.yaml", GATEWAY);
    bench.write(
        "gw.grl",
        r#"rule Store { when state == "Idle" && request.method == "POST" then Respond(202, { "job": "J" }, 0); state = "Moving"; StartTimer("t", 10); Complete(); }
rule Busy { when state == "Moving" && request.method == "POST" then Respond(409, { "error": "busy" }, 0); Complete(); }
rule Done { when timer.name == "t" then state = "Idle"; Complete(); }
rule Never { when event.type == "NEVER" then Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" {
    topology { node Hub: "uut"; mock D[1..2]: "gw.grl" [contract: "gw.yaml"]; }
    rule Go { at 10ms then
        emit Hub -> D1: "POST" path "/devices/1/store" payload { "id": "J1", "bay": 1 };
        emit Hub -> D2: "PUT" path "/x";
    }
}"#,
        42,
        ms(1000),
    );
    let d = outcome.coverage.mocks.get("D").expect("D");
    let counts = |pairs: &[(&str, u64)]| -> BTreeMap<String, u64> {
        pairs.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect()
    };
    assert_eq!(
        d.rules,
        counts(&[("Store", 1), ("Busy", 0), ("Done", 1), ("Never", 0)])
    );
    assert_eq!(d.never_fired(), ["Busy", "Never"]);
    assert_eq!(d.states, counts(&[("Idle", 3), ("Moving", 1)]));
    assert_eq!(
        d.transitions,
        counts(&[("Idle -> Moving", 1), ("Moving -> Idle", 1)])
    );
    assert!(d.unhandled >= 1);
    let operations = counts(&[("POST /devices/{id}/store", 1), ("GET /devices/{id}", 0)]);
    assert_eq!(d.operations.as_ref(), Some(&operations));
    assert_eq!(d.never_exercised(), ["GET /devices/{id}"]);
    let text = outcome.coverage.text();
    assert!(
        text.contains("rules 2/4 fired · never: Busy, Never"),
        "{text}"
    );
    assert!(
        text.contains("contract: 1/2 operations · never: GET /devices/{id}"),
        "{text}"
    );
    let mut twice = outcome.coverage.clone();
    twice.merge(&outcome.coverage);
    let d2 = twice.mocks.get("D").expect("D");
    assert_eq!(d2.rules.get("Store"), Some(&2));
    assert_eq!(d2.transitions.get("Idle -> Moving"), Some(&2));
    assert_eq!(
        d2.operations
            .as_ref()
            .and_then(|o| o.get("POST /devices/{id}/store")),
        Some(&2)
    );
}
