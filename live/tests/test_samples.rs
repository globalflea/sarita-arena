// Copyright (c) 2026 the Sarita project authors

//! The sample UUT end to end (Swift `LiveTests.sampleUUT`, `sampleUUTOverMQTT`, `SuiteTests.liveSuite`), and
//! robustness of live runs. The samples bind the example environment's fixed ports, so they run one after another
//! in one test; they need Node (and a broker plus `npm install` for MQTT) and are skipped, with a message, without.

// Unix only: checks with kill(2) that processes are gone.
// To sort for the Windows test job.
#![cfg(unix)]
#![cfg(feature = "http")]

mod common;

use std::net::TcpListener;
use std::process::Command;

use sarita_arena::lang::{ImportResolver, analyze};
use sarita_arena::plan::compile;
use sarita_arena::run::RunOutcome;
use sarita_arena_live::suite::{SuiteFile, SuiteOptions, run_suite};
use sarita_arena_live::{
    EnvironmentFile, LiveError, LiveRuntime, LiveSettings, ReservedPorts, run_live,
};

use common::needs::{WORKED_EXAMPLE, needs};
use common::{
    broker_available, environment, failures, millis, node_available, plan, temp_dir, workspace,
};

fn sample(env: &str) -> RunOutcome {
    let scenarios = workspace().join("Examples/WorkedExample/Scenarios");
    let file = scenarios.join("live_store_confirm.arena");
    let ast = ImportResolver::new(vec![scenarios.clone()])
        .resolve_file(&file)
        .unwrap();
    analyze(&ast).unwrap();
    let plan = compile(&ast).unwrap();
    let env = EnvironmentFile::load(&scenarios.join(env)).unwrap();
    let runtime = LiveRuntime::new().unwrap();
    let settings = LiveSettings {
        seed: 42,
        max_duration: millis(3000),
    };
    run_live(
        &runtime,
        &plan,
        &env,
        settings,
        None,
        &ReservedPorts::default(),
        &mut |_| {},
    )
    .unwrap()
}

fn nothing_left_running() -> bool {
    let output = Command::new("pgrep")
        .args(["-f", "SampleUUT|server.mjs"])
        .output()
        .unwrap();
    output.stdout.is_empty()
}

#[test]
fn the_sample_uut_stores_an_order_end_to_end_alone_in_a_suite_and_over_mqtt() {
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let outcome = sample("envs/local.arena");
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    let logs: Vec<&str> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "UUT_LOG")
        .map(|f| f.payload.as_str())
        .collect();
    assert!(logs.iter().any(|l| l.contains("order O-1")), "{logs:?}");
    assert!(
        logs.iter().any(|l| l.contains("stored by Device1")),
        "{logs:?}"
    );
    assert!(nothing_left_running());

    let root = workspace();
    let suite =
        SuiteFile::load(&root.join("Examples/WorkedExample/Scenarios/live_suite.arena")).unwrap();
    let options = SuiteOptions {
        project_root: root.clone(),
        ..SuiteOptions::default()
    };
    let runtime = LiveRuntime::new().unwrap();
    let result = run_suite(&suite, &options, &runtime, &mut |_| {}).unwrap();
    assert!(
        result.setup_failures.is_empty(),
        "{:?}",
        result.setup_failures
    );
    assert_eq!(result.entries.len(), 2);
    for entry in &result.entries {
        assert!(
            entry.report.is_success && !entry.is_flaky(),
            "{:?}",
            entry.report.failure_reason
        );
    }
    assert_eq!(result.exit_code(), 0);
    assert!(nothing_left_running());

    let mqtt_installed = root.join("Examples/SampleUUT/node_modules/mqtt").exists();
    if cfg!(feature = "mqtt") && broker_available() && mqtt_installed {
        let outcome = sample("envs/local-mqtt.arena");
        assert!(outcome.report.is_success, "{:?}", failures(&outcome));
        assert!(
            outcome
                .frames
                .iter()
                .any(|f| f.event_type == "UUT_LOG" && f.payload.contains("stored by Device1"))
        );
        assert!(nothing_left_running());
    } else {
        eprintln!(
            "skipped the MQTT sample: needs a broker on 1883 and `npm install` in Examples/SampleUUT"
        );
    }
}

fn run_error(scenario: &str, env: &str) -> LiveError {
    let dir = temp_dir("live-robust");
    let plan = plan(&dir, scenario);
    let env = environment(&dir, env);
    let runtime = LiveRuntime::new().unwrap();
    let settings = LiveSettings {
        seed: 42,
        max_duration: millis(500),
    };
    run_live(
        &runtime,
        &plan,
        &env,
        settings,
        None,
        &ReservedPorts::default(),
        &mut |_| {},
    )
    .unwrap_err()
}

#[test]
fn a_port_in_use_a_missing_variable_and_a_service_that_never_becomes_ready_are_clear_errors() {
    let busy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    let dir = temp_dir("live-robust-grl");
    let rules = common::write(
        &dir,
        "d.grl",
        r#"rule R { when request.method == "GET" then Respond(200, {}); Complete(); }"#,
    );
    let scenario = format!(
        r#"scenario "S" {{ topology {{ node Service: "uut"; mock Dev: "{}"; }} }}"#,
        rules.display()
    );
    let in_use = run_error(
        &scenario,
        &format!(
            r#"environment "t" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; }} mock Dev {{ protocol: "http"; listen: "127.0.0.1:{port}"; }} }}"#
        ),
    );
    assert!(matches!(in_use, LiveError::Listen(..)), "{in_use}");
    let unset = run_error(
        &scenario,
        r#"environment "t" { uut Service { protocol: "http"; url: "${ARENA_TEST_NOT_SET}"; } mock Dev { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    assert!(
        unset
            .to_string()
            .ends_with("cannot resolve ${ARENA_TEST_NOT_SET}"),
        "{unset}"
    );
    let started = std::time::Instant::now();
    let never = run_error(
        &scenario,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:9"; start: "sleep 30"; ready: "GET /health"; readyTimeout: 1s; } mock Dev { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let text = never.to_string();
    assert!(
        text.starts_with("Service did not become ready: GET http://127.0.0.1:9/health:"),
        "{text}"
    );
    assert!(
        text.contains("after 1.0 seconds; `sleep 30` in .: running as pid"),
        "{text}"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    drop(busy);
}

#[test]
fn a_request_to_an_unreachable_real_node_is_a_599_answer() {
    let dir = temp_dir("live-unreachable");
    let rules = common::write(
        &dir,
        "d.grl",
        r#"rule Ok { when request.method == "GET" then Respond(200, {}); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{
    topology {{ node Tester: "client"; node Service: "uut"; mock Dev: "{}"; }}
    rule Go agenda "Init" {{ at 0ms then
        emit Tester -> Service: "GET" path "/x" as r;
        expect response r within 2s {{ status == 599; }};
    }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:9"; } mock Dev { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let outcome = common::run(&plan, &env, millis(1000), &ReservedPorts::default());
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        failures(&outcome)
    );
}
