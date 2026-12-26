// Copyright (c) 2026 the Sarita project authors

//! `shell` and `http` actions in the run loop, with a scripted stand-in for the live side: the
//! loop hands each action over and goes on; the result arrives through the inbox as `ACTION_DONE` and becomes the
//! named value; reading it before then fails a check with a message; an overrun is a `hook` failure; an action that
//! cannot start is a `LIVE_ERROR`; an action still running at the end is `ACTION_STOPPED`; a virtual run refuses.

mod common;

use common::outside::run_scripted;
use common::runs::{ms, of_type, plan, run, summaries};
use sarita_arena::report::FailureKind;
use sarita_arena::run::{ActionOutcome, OutsideRequest};
use sarita_arena::value::{Object, Value};

fn scenario(rules: &str) -> String {
    format!(
        r#"scenario "Act" {{
    topology {{ node Service: "server"; }}
    rule Rows {{ at 3s then shell "./rows.sh" timeout 2s as rows; }}
{rules}
}}"#
    )
}

fn shell_result(output: &str) -> ActionOutcome {
    let mut value = Object::from([
        ("exit".to_owned(), Value::Integer(0)),
        ("exitSignal".to_owned(), Value::Null),
        ("output".to_owned(), Value::String(output.into())),
        ("truncated".to_owned(), Value::Boolean(false)),
        ("took".to_owned(), Value::String("00:00:00.500".into())),
        ("tookMs".to_owned(), Value::Integer(500)),
    ]);
    if let Ok(json) = sarita_arena::value::decode_json(output.trim().as_bytes()) {
        value.insert("json".into(), json);
    }
    ActionOutcome::Done(value)
}

#[test]
fn a_result_arrives_through_the_inbox_and_a_later_check_reads_it() {
    let plan = plan(&scenario(
        r#"    rule Check { at 4s then require that rows.exit == 0 && rows.json.count == 1 && rows.output contains "count"; }"#,
    ));
    let (outcome, started) = run_scripted(&plan, ms(5_000), |_| {
        Some((500, shell_result("{\"count\": 1}\n")))
    });
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        summaries(&outcome.report)
    );
    assert_eq!(started.len(), 1);
    assert_eq!(
        started[0].request,
        OutsideRequest::Shell {
            command: "./rows.sh".into()
        }
    );
    assert_eq!(
        started[0].location.as_ref().map(ToString::to_string),
        Some("test.arena:3:28".into())
    );
    let begun = of_type(&outcome.frames, "ACTION_STARTED");
    assert_eq!(begun[0].source_node, "Coordinator");
    assert_eq!(
        begun[0].payload,
        r#"{"kind":"shell","name":"rows","timeout":"00:00:02.000"}"#
    );
    let done = of_type(&outcome.frames, "ACTION_DONE");
    assert_eq!(done[0].timestamp.clock_string(), "00:00:03.500");
    assert_eq!(
        done[0].payload,
        r#"{"exit":0,"kind":"shell","name":"rows","output":"{\"count\": 1}\n","took":"00:00:00.500","tookMs":500}"#
    );
}

#[test]
fn reading_a_result_before_it_arrives_fails_and_says_whether_the_action_ran() {
    let plan = plan(&scenario(
        r#"    rule Before { at 1s then expect that rows.exit == 0; }
    rule During { at 3200ms then expect that rows.exit == 0; }"#,
    ));
    let (outcome, _) = run_scripted(&plan, ms(5_000), |_| Some((500, shell_result("x"))));
    let messages: Vec<&str> = outcome
        .report
        .failures
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "expect that (rows.exit == 0): 'rows' has no value yet: the shell action at test.arena:3:28 has not run",
            "expect that (rows.exit == 0): 'rows' has no value yet: the shell action at test.arena:3:28 has not finished",
        ]
    );
}

#[test]
fn output_that_is_not_json_gives_no_json_and_reading_it_says_so() {
    let plan = plan(&scenario(
        r#"    rule Check { at 4s then expect that rows.json.count == 1; expect that rows.output == "plain text"; }"#,
    ));
    let (outcome, _) = run_scripted(&plan, ms(5_000), |_| Some((10, shell_result("plain text"))));
    assert_eq!(
        summaries(&outcome.report),
        [
            "test.arena:4:29: expectation failed: expect that (rows.json.count == 1): 'rows.json' has no value: the output of the shell action at test.arena:3:28 is not JSON (expected (rows.json.count == 1); actual 'rows.json' has no value: the output of the shell action at test.arena:3:28 is not JSON)"
        ]
    );
}

#[test]
fn an_action_over_its_limit_is_a_hook_failure_and_leaves_no_value() {
    let plan = plan(&scenario(
        r#"    rule Check { at 6s then expect that rows.exit == 0; }"#,
    ));
    let (outcome, _) = run_scripted(&plan, ms(7_000), |_| Some((2_000, ActionOutcome::Overrun)));
    assert_eq!(
        summaries(&outcome.report),
        [
            "test.arena:3:28: hook failed: shell action 'rows' failed: still running after 00:00:02.000 (stopped)",
            "test.arena:4:29: expectation failed: expect that (rows.exit == 0): 'rows' has no value: the shell action at test.arena:3:28 was stopped at its time limit (expected (rows.exit == 0); actual 'rows' has no value: the shell action at test.arena:3:28 was stopped at its time limit)",
        ]
    );
    assert_eq!(outcome.report.failures[0].kind, FailureKind::Hook);
    let done = of_type(&outcome.frames, "ACTION_DONE");
    assert_eq!(
        done[0].payload,
        r#"{"kind":"shell","name":"rows","stopped":"still running after 00:00:02.000 (stopped)","took":"00:00:02.000","tookMs":2000}"#
    );
}

#[test]
fn an_action_that_cannot_start_is_a_live_error_and_a_non_zero_exit_is_not_a_failure() {
    let plan = plan(&scenario(""));
    let (outcome, _) = run_scripted(&plan, ms(5_000), |_| {
        Some((
            5,
            ActionOutcome::Failed("could not run: no such directory".into()),
        ))
    });
    assert_eq!(
        summaries(&outcome.report),
        [
            "test.arena:3:28: runtime failed: shell action 'rows' could not be started: could not run: no such directory"
        ]
    );
    assert_eq!(of_type(&outcome.frames, "LIVE_ERROR").len(), 1);

    let (outcome, _) = run_scripted(&plan, ms(5_000), |_| {
        let mut value = Object::new();
        value.insert("exit".into(), Value::Integer(3));
        Some((5, ActionOutcome::Done(value)))
    });
    assert!(outcome.report.failures.is_empty());
}

#[test]
fn an_action_still_running_when_the_run_ends_is_recorded_and_is_not_a_failure() {
    let plan = plan(&scenario(""));
    let (outcome, _) = run_scripted(&plan, ms(4_000), |_| None);
    assert!(outcome.report.failures.is_empty());
    let stopped = of_type(&outcome.frames, "ACTION_STOPPED");
    assert_eq!(
        stopped[0].payload,
        r#"{"kind":"shell","name":"rows","reason":"still running when the run ended: its process group is ended"}"#
    );
}

#[test]
fn an_http_action_hands_over_its_method_url_headers_and_evaluated_body() {
    let source = r#"scenario "Act" {
    topology { node Service: "server"; }
    rule Call { at 1s then http POST "${Service.url}/task" headers { "x-try": "2" } payload { "id": 3 + 4 } timeout 1s as call; }
    rule Check { at 2s then require that call.status == 201 && call.body.ok == true; }
}"#;
    let (outcome, started) = run_scripted(&plan(source), ms(3_000), |_| {
        let mut value = Object::new();
        value.insert("status".into(), Value::Integer(201));
        value.insert(
            "body".into(),
            Value::Object([("ok".to_owned(), Value::Boolean(true))].into()),
        );
        Some((100, ActionOutcome::Done(value)))
    });
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        summaries(&outcome.report)
    );
    let OutsideRequest::Http {
        method,
        url,
        headers,
        body,
    } = &started[0].request
    else {
        panic!("{:?}", started[0]);
    };
    assert_eq!(
        (method.as_str(), url.as_str()),
        ("POST", "${Service.url}/task")
    );
    assert_eq!(headers.get("x-try").map(String::as_str), Some("2"));
    assert_eq!(body.canonical_json(), r#"{"id":7}"#);
    let done = of_type(&outcome.frames, "ACTION_DONE");
    assert_eq!(
        done[0].payload,
        r#"{"body":"{\"ok\":true}","kind":"http","name":"call","status":201,"took":"00:00:00.100","tookMs":100}"#
    );
}

#[test]
fn a_virtual_run_cannot_run_actions_and_the_plan_says_why_it_is_refused() {
    let source = scenario("");
    let (report, _) = run(&source, ms(4_000));
    assert_eq!(
        summaries(&report),
        [
            "test.arena:3:28: runtime failed: shell action 'rows' could not be started: shell and http actions run only in a live run (run --env)"
        ]
    );
    assert_eq!(
        plan(&source).live_only_refusal("sweep").as_deref(),
        Some(
            "test.arena:3:28: shell action 'rows' runs only in a live run (run --env); sweep cannot run it"
        )
    );
    assert_eq!(
        plan(&scenario("").replace("shell \"./rows.sh\" timeout 2s as rows;", "log \"x\";"))
            .live_only_refusal("sweep"),
        None
    );
}
