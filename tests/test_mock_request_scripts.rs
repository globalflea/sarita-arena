// Copyright (c) 2026 the Sarita project authors

//! A mock's own requests from JavaScript and TypeScript: the SDK's `request` effect, the
//! answer as `ctx.response` in a handler, `defineMachine`'s `request` action and its `response` and `response:TAG`
//! transitions, and the checks of the effect.

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::run::RunOutcome;

const SERVICE: &str = r#"
rule Report { when request.method == "POST" && request.path == "/api/report"
    then Record("SEEN", { "headers": request.headers, "body": request.body }); RespondWith(201, { "ok": true }, { "x-reply": "yes" }); Complete(); }"#;

const RULES: &str = r#"
rule Task { when request.method == "POST" && request.path == "/task" then Handle("task"); Complete(); }
rule Answered { when response.status > 0 then Handle("answered"); Complete(); }"#;

/// Runs `Panel` → `Caller` (`caller`: a rules file, with `script` beside it when given) → `Service`.
fn run(bench: &Bench, caller: &str, script: Option<&str>) -> RunOutcome {
    bench.write("service.grl", SERVICE);
    let declaration = match script {
        Some(file) => format!(r#""{caller}" [script: "{file}"]"#),
        None => format!(r#""{caller}""#),
    };
    bench.run(
        &format!(
            r#"scenario "S" {{
    topology {{ node Panel: "client"; mock Caller: {declaration}; mock Service: "service.grl"; }}
    rule Go {{ at 0ms then emit Panel -> Caller: "POST" path "/task" payload {{ "id": 7 }} as task;
        expect response task within 10ms {{ status == 200; }}; }}
}}"#
        ),
        42,
        ms(2000),
    )
}

fn errors(outcome: &RunOutcome) -> Vec<String> {
    of_type(&outcome.frames, "MOCK_ERROR")
        .iter()
        .map(|f| f.payload.clone())
        .collect()
}

#[test]
fn a_handler_makes_a_request_with_the_sdk_and_another_handler_reads_the_answer_and_its_tag() {
    let bench = Bench::new();
    bench.write("caller.grl", RULES);
    bench.write(
        "caller.mjs",
        r#"import { defineMock, respond, request, record } from "@sarita-arena/sdk";
export default defineMock({
  handlers: {
    task(ctx) {
      return [respond(200), request("Service", "POST", "/api/report", { done: ctx.request.body.id },
                                    { "x-one": "1", "x-two": "two" }, 200, { kind: "report", n: 1 })];
    },
    answered(ctx) {
      return [record("ANSWERED", { status: ctx.response.status, body: ctx.response.body,
                                   headers: ctx.response.headers, tag: ctx.response.tag, source: ctx.response.source })];
    },
  },
});
"#,
    );
    let outcome = run(&bench, "caller.grl", Some("caller.mjs"));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let seen = of_type(&outcome.frames, "SEEN");
    assert_eq!(seen[0].timestamp, ms(202));
    assert_eq!(
        seen[0].payload,
        r#"{"body":{"done":7},"headers":{"x-one":"1","x-two":"two"}}"#
    );
    assert_eq!(
        of_type(&outcome.frames, "ANSWERED")[0].payload,
        r#"{"body":{"ok":true},"headers":{"x-reply":"yes"},"source":"Service","status":201,"tag":{"kind":"report","n":1}}"#
    );
    assert_eq!(outcome.coverage.mocks["Caller"].rules["Answered"], 1);
}

#[test]
fn bad_request_effects_are_refused_with_a_message() {
    let cases = [
        (
            r#"{ effect: "request", target: "Service", method: "POST" }"#,
            "handler task: request needs a target, a method and a path",
        ),
        (
            r#"request("Service", "P-OST", "/x")"#,
            "handler task: request: the method must be letters only (GET, POST, …), got 'P-OST'",
        ),
        (
            r#"request("Service", "POST", "x")"#,
            "handler task: request: the path must start with '/' and hold no spaces or control characters, got 'x'",
        ),
        (
            r#"request("Service", "POST", "/x", null, "h")"#,
            "handler task: request headers must be an object",
        ),
        (
            r#"request("Service", "POST", "/x", null, {}, 1e11)"#,
            "handler task: request delay must be a non-negative number of milliseconds, at most 10000000000 (about 115 days), got 100000000000.0",
        ),
    ];
    for (effect, message) in cases {
        let bench = Bench::new();
        bench.write("caller.grl", RULES);
        bench.write(
            "caller.mjs",
            &format!(
                r#"import {{ defineMock, respond, request }} from "@sarita-arena/sdk";
export default defineMock({{ handlers: {{ task() {{ return [respond(200), {effect}]; }}, answered() {{ return []; }} }} }});
"#
            ),
        );
        let outcome = run(&bench, "caller.grl", Some("caller.mjs"));
        assert_eq!(errors(&outcome), [message], "{effect}");
        assert!(of_type(&outcome.frames, "SEEN").is_empty(), "{effect}");
    }
}

const MACHINE: &str = r#"import { defineMachine } from "@sarita-arena/sdk";
export default defineMachine({
  initial: "Idle",
  states: {
    Idle: {
      on: {
        "POST /task": {
          target: "Waiting",
          respond: [200, {}],
          request: ["Service", "POST", "/api/report", { done: "$request.body.id" }, { "x-one": "1" }, 200, "report"],
        },
      },
    },
    Waiting: {
      on: {
        "response:report": { target: "Reported", record: ["REPORTED", { status: "$response.status" }] },
      },
    },
    Reported: {
      on: { "response": { record: ["OTHER", {}] } },
    },
  },
});
"#;

#[test]
fn a_machine_makes_a_request_and_moves_on_the_answer_with_its_tag() {
    let bench = Bench::new();
    bench.write("caller.machine.mjs", MACHINE);
    let outcome = run(&bench, "caller.machine.mjs", None);
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert_eq!(
        of_type(&outcome.frames, "SEEN")[0].payload,
        r#"{"body":{"done":7},"headers":{"x-one":"1"}}"#
    );
    assert_eq!(
        of_type(&outcome.frames, "REPORTED")[0].payload,
        r#"{"status":201}"#
    );
    assert!(of_type(&outcome.frames, "OTHER").is_empty());
    let coverage = &outcome.coverage.mocks["Caller"];
    assert_eq!(coverage.transitions["Waiting -> Reported"], 1);
    // A rule fired on the answer points at the module's line of its transition.
    let fired = of_type(&outcome.frames, "RULE_FIRED");
    assert!(
        fired
            .iter()
            .any(|f| f.payload.contains("caller.machine.mjs:16")),
        "{:?}",
        fired.iter().map(|f| f.payload.clone()).collect::<Vec<_>>()
    );
}

#[test]
fn a_machine_request_that_is_not_a_list_of_at_least_three_is_refused_at_load() {
    let bench = Bench::new();
    bench.write(
        "caller.machine.mjs",
        &MACHINE.replace(
            r#"request: ["Service", "POST", "/api/report", { done: "$request.body.id" }, { "x-one": "1" }, 200, "report"]"#,
            r#"request: ["Service", "POST"]"#,
        ),
    );
    let outcome = run(&bench, "caller.machine.mjs", None);
    let errors = errors(&outcome);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].ends_with(
            "defineMachine: Idle → POST /task: request is [target, method, path, body, headers, delayMs, tag]"
        ),
        "{errors:?}"
    );
}

#[test]
fn a_typescript_module_makes_a_request_when_esbuild_is_found() {
    let bench = Bench::new();
    bench.write("caller.grl", RULES);
    let module = bench.write(
        "caller.ts",
        r#"import { defineMock, respond, request, record } from "@sarita-arena/sdk";
interface Ctx { request?: { body: { id: number } }; response?: { status: number; tag: string } }
export default defineMock({
  handlers: {
    task: (ctx: Ctx) => [respond(200), request("Service", "POST", "/api/report", { done: ctx.request!.body.id }, {}, 0, "ts")],
    answered: (ctx: Ctx) => [record("ANSWERED", { status: ctx.response!.status, tag: ctx.response!.tag })],
  },
});
"#,
    );
    if sarita_arena_js::esbuild_near(&module).is_none() {
        eprintln!("skipped: esbuild not found");
        return;
    }
    let outcome = run(&bench, "caller.grl", Some("caller.ts"));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert_eq!(
        of_type(&outcome.frames, "ANSWERED")[0].payload,
        r#"{"status":201,"tag":"ts"}"#
    );
}
