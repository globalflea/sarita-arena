// Copyright (c) 2026 the Sarita project authors

//! Mocks with JavaScript (stage 13): functions and handlers next to GRL, and `defineMachine` (Swift
//! `MockScriptTests`, the JavaScript parts of `RobustnessTests`).

mod common;

use common::bench::{Bench, run_plan};
use common::runs::{ms, of_type, summaries};

const DEVICE_RULES: &str = r#"
rule Store salience 10 { when state == "Idle" && request.method == "POST" then Handle("accept", request.body.bay); state = "Moving"; StartTimer("travel", TravelTime(request.body.bay)); Complete(); }
rule Busy salience 5 { when state != "Idle" && request.method == "POST" then Handle("reject"); Complete(); }
rule Done { when timer.name == "travel" then state = "Idle"; Send("Hub", "JOB_DONE", { "stored": stored, "stamp": StampNow() }); Complete(); }
rule Roll { when start == true then Record("ROLL", { "r": Roll() }); Complete(); }
rule Boom { when event.type == "BOOM" then Handle("boom"); Complete(); }
rule Spin { when event.type == "SPIN" then Record("SPUN", { "n": Spin() }); Complete(); }
"#;

const DEVICE_SCRIPT: &str = r#"
import { defineMock, respond, set, log } from "@sarita-arena/sdk";
import { distance } from "./geometry.mjs";

export default defineMock({
  functions: {
    TravelTime: (bay) => 1000 + distance(bay) * 100,
    StampNow: () => new Date().toISOString(),
    Roll: () => Math.random(),
    Spin: () => { for (;;) {} },
  },
  handlers: {
    accept(ctx) {
      return [respond(202, { bay: ctx.args[0], device: ctx.self.id }), set("stored", (ctx.facts.stored ?? 0) + 1),
              log("accepted " + ctx.request.path)];
    },
    reject(ctx) { return [respond(409, { error: "busy", state: ctx.state })]; },
    boom() { throw new Error("jammed"); },
  },
});
"#;

fn device() -> Bench {
    let bench = Bench::new();
    bench.write("device.grl", DEVICE_RULES);
    bench.write("device.mjs", DEVICE_SCRIPT);
    bench.write(
        "geometry.mjs",
        "export const distance = (bay) => bay * 2;\n",
    );
    bench
}

#[test]
fn functions_and_handlers_give_effects_facts_imports_and_virtual_dates() {
    let outcome = device().run(
        r#"scenario "S" {
            topology { node Hub: "uut"; mock D: "device.grl" [script: "device.mjs"]; }
            rule Go { at 10ms then
                emit Hub -> D: "POST" path "/devices/1/store" payload { "bay": 3 } as a;
                expect response a within 100ms { status == 202; body.device == "D"; body.bay == 3; };
            }
            rule Again { at 20ms then
                emit Hub -> D: "POST" path "/devices/1/store" payload { "bay": 4 } as b;
                expect response b within 100ms { status == 409; body.state == "Moving"; };
                expect delivery D -> Hub: "JOB_DONE" where body.stored == 1 && body.stamp matches "^1970-01-01T00:00:01[.]6" within 2s;
            }
        }"#,
        42,
        ms(3000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert!(
        of_type(&outcome.frames, "LOG")
            .iter()
            .any(|f| f.payload == "accepted /devices/1/store")
    );
}

#[test]
fn math_random_is_the_mocks_seeded_stream() {
    let roll = |seed| {
        let outcome = device().run(
            r#"scenario "S" { topology { node Hub: "uut"; mock D: "device.grl" [script: "device.mjs"]; } }"#,
            seed,
            ms(10),
        );
        of_type(&outcome.frames, "ROLL")
            .first()
            .map(|f| f.payload.clone())
    };
    assert_eq!(roll(7), roll(7));
    assert_ne!(roll(7), roll(8));
}

#[test]
fn a_throwing_handler_and_a_runaway_function_fail_the_mock_with_the_javascript_error() {
    let outcome = device().run(
        r#"scenario "S" {
            topology { node Hub: "uut"; mock D: "device.grl" [script: "device.mjs"]; }
            rule Go { at 10ms then emit Hub -> D: "BOOM"; emit Hub -> D: "SPIN"; }
        }"#,
        42,
        ms(1000),
    );
    let messages: Vec<&str> = outcome
        .report
        .failures
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("jammed") && m.contains("device.mjs")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|m| m.contains("interrupted")),
        "{messages:?}"
    );
}

#[test]
fn handler_delays_too_long_to_schedule_and_bad_statuses_are_invalid_effects() {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Get { when request.method == "GET" then Handle("late"); Complete(); }"#,
    );
    bench.write(
        "d.mjs",
        r#"import { defineMock, respond, send, startTimer } from "@sarita-arena/sdk";
export default defineMock({ handlers: {
  late: () => [send("Hub", "LATE", null, 1e20), startTimer("t", 1e20), respond(200, {}, {}, 1e20), respond(99999)],
} });"#,
    );
    let outcome = bench.run(
        r#"scenario "S" { topology { node Hub: "uut"; mock D: "d.grl" [script: "d.mjs"]; }
            rule R { at 10ms then emit Hub -> D: "GET" path "/" as a; expect response a within 100ms { status == 501; }; } }"#,
        42,
        ms(1000),
    );
    let messages: Vec<&str> = outcome
        .report
        .failures
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    for kind in ["send", "startTimer", "respond"] {
        let wanted = format!("handler late: {kind} delay must be");
        assert!(
            messages
                .iter()
                .any(|m| m.contains(&wanted) && m.contains("at most")),
            "{kind}: {messages:?}"
        );
    }
    assert!(
        messages
            .iter()
            .any(|m| m.contains("respond needs a status from 100 to 599")),
        "{messages:?}"
    );
    assert!(!of_type(&outcome.frames, "RESPONSE").is_empty());
}

#[test]
fn a_typescript_module_needs_esbuild_or_says_so() {
    let bench = Bench::new();
    bench.write("device.ts", "export default 1;\n");
    let outcome = bench.run(
        r#"scenario "S" { topology { node Hub: "uut"; mock D: "device.ts"; } }"#,
        42,
        ms(10),
    );
    if sarita_arena_js::esbuild_near(&bench.dir.join("device.ts")).is_none() {
        let messages: Vec<&str> = outcome
            .report
            .failures
            .iter()
            .map(|f| f.message.as_str())
            .collect();
        assert!(
            messages
                .iter()
                .any(|m| m.contains("TypeScript needs esbuild")),
            "{messages:?}"
        );
    }
}

#[test]
fn a_typescript_module_is_bundled_with_esbuild_when_esbuild_is_found() {
    // Swift `MockScriptTests.typeScript`: types are stripped, `defineMachine` and a function work as in JavaScript.
    let bench = Bench::new();
    let module = bench.write(
        "device.ts",
        r#"import { defineMachine } from "@sarita-arena/sdk";
interface Job { id: string }
const travel = (job: Job): number => job.id.length * 100;
export default defineMachine({
  initial: "Idle",
  states: { Idle: { on: { "POST /store": { respond: [202, { t: "$Travel(request.body)" }] } } } },
  functions: { Travel: travel },
});
"#,
    );
    if sarita_arena_js::esbuild_near(&module).is_none() {
        eprintln!("skipped: esbuild not found");
        return;
    }
    let outcome = bench.run(
        r#"scenario "S" {
            topology { node Hub: "uut"; mock D: "device.ts"; }
            rule Go { at 10ms then
                emit Hub -> D: "POST" path "/store" payload { "id": "J12" } as a;
                expect response a within 100ms { status == 202; body.t == 300; };
            }
        }"#,
        42,
        ms(1_000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
}

#[test]
fn instances_of_a_template_share_its_module_within_a_run_and_never_across_runs() {
    let bench = Bench::new();
    bench.write(
        "count.grl",
        r#"rule Count { when event.type == "TICK" then Record("COUNT", { "n": Next() }); Complete(); }"#,
    );
    bench.write(
        "count.mjs",
        "import { defineMock } from \"@sarita-arena/sdk\";\nlet n = 0;\nexport default defineMock({ functions: { Next: () => { n += 1; return n; } } });\n",
    );
    let plan = bench.plan(
        r#"scenario "S" {
            topology { node Hub: "uut"; mock C[1..3]: "count.grl" [script: "count.mjs"]; link Hub <-> C[*] [latency: 1ms]; }
            rule Go { at 10ms then emit Hub -> C1: "TICK"; emit Hub -> C2: "TICK"; emit Hub -> C3: "TICK"; emit Hub -> C1: "TICK"; }
        }"#,
    );
    let counts = |outcome: &sarita_arena::run::RunOutcome| -> Vec<String> {
        of_type(&outcome.frames, "COUNT")
            .iter()
            .map(|f| f.payload.clone())
            .collect()
    };
    // Swift's numbering: one module for the template, so module-level variables are shared by its instances.
    let expected = ["{\"n\":1}", "{\"n\":2}", "{\"n\":3}", "{\"n\":4}"];
    let first = run_plan(&plan, 42, ms(100));
    assert_eq!(counts(&first), expected, "{:?}", summaries(&first.report));
    // A second run of the same plan starts from a fresh module.
    assert_eq!(counts(&run_plan(&plan, 42, ms(100))), expected);
}
