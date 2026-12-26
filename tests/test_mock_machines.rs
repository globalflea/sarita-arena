// Copyright (c) 2026 the Sarita project authors

//! `defineMachine` mocks (stage 13): compiled to GRL, transitions, timers, sends, source lines, the compiler's checks
//! (Swift `MockScriptTests.machine`, `machineErrors`, `RobustnessTests.grlQuote`).

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::mock::compile_machine;
use sarita_arena::value::decode_json;

const MACHINE: &str = r#"import { defineMachine } from "@sarita-arena/sdk";

export default defineMachine({
  initial: "Idle",
  states: {
    Idle: {
      on: {
        "POST /devices/{id}/store": {
          target: "Moving",
          respond: [202, { job: "$request.body.id" }],
          set: { job: "$request.body.id" },
          startTimer: ["travel", "TravelTime"],
        },
      },
    },
    Moving: {
      on: {
        "POST /devices/{id}/store": { respond: [409, { error: "busy" }] },
        "timer:travel": { target: "Idle", send: ["Hub", "JOB_DONE", { job: "$job" }] },
      },
    },
  },
  functions: { TravelTime: () => 500 },
});
"#;

#[test]
fn define_machine_compiles_to_grl_and_rule_fired_points_at_the_module_line() {
    let bench = Bench::new();
    bench.write("device.machine.mjs", MACHINE);
    let outcome = bench.run(
        r#"scenario "S" {
            topology { node Hub: "uut"; mock Device[1..2]: "device.machine.mjs"; }
            rule Go { at 10ms then
                emit Hub -> Device1: "POST" path "/devices/1/store" payload { "id": "J1" } as a;
                emit Hub -> Device1: "POST" path "/devices/1/store" payload { "id": "J2" } as b;
                expect response a within 100ms { status == 202; body.job == "J1"; };
                expect response b within 100ms { status == 409; };
                expect delivery Device1 -> Hub: "JOB_DONE" where body.job == "J1" within 1s;
                expect no delivery Device2 -> Hub: "JOB_DONE";
            }
        }"#,
        42,
        ms(2000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let line = 1 + MACHINE
        .lines()
        .position(|l| l.contains("\"POST /devices/{id}/store\": {"))
        .unwrap_or(0);
    let wanted = format!("device.machine.mjs:{line}");
    assert!(
        of_type(&outcome.frames, "RULE_FIRED")
            .iter()
            .any(|f| f.payload.contains(&wanted)),
        "{wanted}"
    );
    assert!(
        of_type(&outcome.frames, "STATE_CHANGE")
            .iter()
            .any(|f| f.payload.contains("\"to\":\"Moving\""))
    );
}

#[test]
fn the_machine_compiler_checks_states_events_and_targets() {
    let compile =
        |json: &str| compile_machine(&decode_json(json.as_bytes()).expect("json"), "m.js", None);
    assert!(compile(r#"{"initial": "Nope", "states": {"Idle": {}}}"#).is_err());
    assert!(compile(r#"{"states": {"Idle": {"on": {"POST /x": {"target": "Gone"}}}}}"#).is_err());
    assert!(compile(r#"{"states": {"Idle": {"on": {"whenever": {}}}}}"#).is_err());
    assert!(compile(r#"{"states": {"Idle": {"on": {"POST /x": {"record": []}}}}}"#).is_err());
    assert!(compile(r#"{"states": {"Idle": {"on": {"POST /x": {"set": {"a b": 1}}}}}}"#).is_err());
    let ok = compile(r#"{"states": {"Idle": {"on": {"event:PING": {"send": ["Hub", "PONG", {"n": "$event.data.n"}, 5]}}}}}"#)
        .expect("compiles");
    assert!(ok.grl.contains(r#"event.type == "PING""#));
    assert!(
        ok.grl
            .contains(r#"Send("Hub", "PONG", { "n": event.data.n }, 5);"#)
    );
    // `Idle-A` and `Idle_A` no longer collide.
    let both = compile(
        r#"{"states": {"Idle-A": {"on": {"start": {}}}, "Idle_A": {"on": {"start": {}}}}}"#,
    )
    .expect("compiles");
    assert!(
        both.grl.contains("rule Idle_A_0 ") && both.grl.contains("rule Idle_A_2_0 "),
        "{}",
        both.grl
    );
}

#[test]
fn grl_literals_from_define_machine_keep_newlines_tabs_quotes_and_backslashes() {
    let bench = Bench::new();
    bench.write(
        "m.mjs",
        r#"import { defineMachine } from "@sarita-arena/sdk";
export default defineMachine({ initial: "Idle", states: { Idle: { on: {
  "GET /x": { respond: [200, { text: "line 1\nline 2\r\n\t\"q\" \\ end" }] },
} } } });"#,
    );
    let outcome = bench.run(
        r#"scenario "S" { topology { node Hub: "uut"; mock D: "m.mjs"; }
            rule R { at 10ms then emit Hub -> D: "GET" path "/x" as a; expect response a within 100ms { status == 200; }; } }"#,
        42,
        ms(1000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let response = of_type(&outcome.frames, "RESPONSE");
    let payload = decode_json(
        response
            .first()
            .map_or("", |f| f.payload.as_str())
            .as_bytes(),
    )
    .expect("json");
    let text = payload
        .get("body")
        .and_then(|b| b.get("text"))
        .and_then(|t| t.as_str());
    assert_eq!(text, Some("line 1\nline 2\r\n\t\"q\" \\ end"));
}
