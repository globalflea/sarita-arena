// Copyright (c) 2026 the Sarita project authors

//! The core acceptance of step 5: moving the protocol end out of process changes nothing a user checks. Each test
//! runs the same scenario (or suite) against the same sample service with the built-in transports and through
//! `sarita-arena-net-adapter` (started by Arena over its Unix socket), and compares exit codes, reports, frames
//! (types, sources, targets, payloads, order), log lines and JUnit after normalising only what must differ
//! (`common/normalise.rs`). Needs Node (and for MQTT a broker on 127.0.0.1:1883 and the sample service's `mqtt`
//! package); skipped without, unless `ARENA_CI_STRICT=1`.

mod common;

use std::path::PathBuf;

use common::needs::{GUIDE, WORKED_EXAMPLE, needs};
use common::{
    assert_same, broker, can_run, compare_run, compare_suite, fixtures, guide, on_path, package,
    serial,
};

fn node() -> bool {
    can_run("node", on_path("node"))
}

fn shop() -> (PathBuf, PathBuf) {
    (
        guide().join("service/envs/local.arena"),
        guide().join("adapters/envs/shop-net.arena"),
    )
}

fn probes() -> PathBuf {
    fixtures().join("..")
}

#[test]
fn the_guide_shop_scenarios_are_the_same_through_the_net_adapter() {
    let _ports = serial();
    if !needs(GUIDE) {
        return;
    }
    if !node() {
        return;
    }
    let (builtin, net) = shop();
    // t1: HTTP both ways, an event from the mock, readiness and reset; t2: a declined charge; t3: a status fault on
    // the mock's answers; t4: a stall of what the outside sends to the mock, applied at the adapter.
    // A live run lasts its limit (it cannot know that nothing more will come): each as short as it allows.
    for (t, max) in [
        ("t1_order_paid", "2s"),
        ("t2_declined", "2s"),
        ("t3_payments_down", "3s"),
        ("t4_payments_slow", "3500ms"),
    ] {
        let scenario = guide().join(format!("service/{t}.arena"));
        assert_same(t, &compare_run(t, &scenario, &builtin, &net, max));
    }
}

#[test]
fn disconnect_coordinator_stalls_and_a_failure_are_the_same_through_the_net_adapter() {
    let _ports = serial();
    if !needs(GUIDE) {
        return;
    }
    if !node() {
        return;
    }
    let (builtin, net) = shop();
    for (n, max) in [
        ("n01_disconnect", "3s"),
        ("n02_stalls", "2s"),
        ("n03_fails", "1500ms"),
    ] {
        let scenario = fixtures().join(format!("{n}.arena"));
        assert_same(n, &compare_run(n, &scenario, &builtin, &net, max));
    }
}

#[test]
fn the_probe_scenarios_are_the_same_through_the_net_adapter() {
    let _ports = serial();
    if !node() {
        return;
    }
    // l02: a slow answer and a mock that never answers in time; l04: a contract on live traffic; l05: a service
    // that ignores SIGTERM; l06 below.
    for (case, scenario, env, max) in [
        ("l02_slow_silent", "l02_slow", "env_probe", "3s"),
        ("l04_contract", "l04_contract", "env_contract", "2s"),
        ("l05_ignores_term", "l05_term", "env_ignores_term", "2s"),
        // l06: a mock's own request to the service, and the answer back at the mock.
        (
            "l06_mock_request",
            "l06_mock_request",
            "env_probe",
            "1500ms",
        ),
    ] {
        let scenario = probes().join(format!("{scenario}.arena"));
        let builtin = probes().join(format!("{env}.arena"));
        let net = fixtures().join(format!("{env}.arena"));
        assert_same(case, &compare_run(case, &scenario, &builtin, &net, max));
    }
}

#[test]
fn a_mock_request_to_a_service_behind_the_net_adapter_is_answered_back_at_the_mock() {
    let _ports = serial();
    if !node() {
        return;
    }
    // l06 through the adapter alone: it passes (the equivalence above holds even when both sides fail).
    let scenario = probes().join("l06_mock_request.arena");
    let out = common::scratch("l06_through_net");
    let ran = common::run(
        &scenario,
        &fixtures().join("env_probe.arena"),
        "1500ms",
        &out,
        &[],
    );
    let _ = std::fs::remove_dir_all(&out);
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.trace.contains(r#""eventType":"ANSWERED""#),
        "{}",
        ran.trace
    );
}

#[test]
fn the_worked_example_over_http_is_the_same_through_the_net_adapter() {
    let _ports = serial();
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    if !node() {
        return;
    }
    // The worked example's mock template: its instances on one listener, the template's `${….url}`, the events path,
    // readyTimeout and reset.
    let example = package().join("Examples/WorkedExample/Scenarios");
    let scenario = example.join("live_store_confirm.arena");
    let builtin = example.join("envs/local.arena");
    let net = fixtures().join("env_example.arena");
    assert_same(
        "example_http",
        &compare_run("example_http", &scenario, &builtin, &net, "3s"),
    );
}

#[test]
fn the_worked_example_over_mqtt_is_the_same_through_the_net_adapter() {
    let _ports = serial();
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    let sample = package().join("Examples/SampleUUT/node_modules/mqtt");
    if !node() || !can_run("an MQTT broker on 127.0.0.1:1883", broker()) {
        return;
    }
    if !can_run("the sample service's mqtt package", sample.is_dir()) {
        return;
    }
    let example = package().join("Examples/WorkedExample/Scenarios");
    let builtin = example.join("envs/local-mqtt.arena");
    let net = fixtures().join("env_example_mqtt.arena");
    let scenario = example.join("live_store_confirm.arena");
    assert_same(
        "example_mqtt",
        &compare_run("example_mqtt", &scenario, &builtin, &net, "3s"),
    );
    // A device's connection dropped (its Last Will) and back.
    let scenario = fixtures().join("n04_mqtt_disconnect.arena");
    assert_same(
        "n04",
        &compare_run("n04_mqtt_disconnect", &scenario, &builtin, &net, "4s"),
    );
}

#[test]
fn suites_are_the_same_through_the_net_adapter() {
    let _ports = serial();
    if !node() {
        return;
    }
    // A suite starts its uuts once (Reset before each scenario, readiness checked at Configure, not AwaitNode).
    let cwd = common::workspace();
    for (case, builtin, net) in [
        ("suite_shop", "suite_shop", "suite_shop_net"),
        ("suite_probe", "suite_probe", "suite_probe_net"),
    ] {
        // The shop is the guide's service.
        if case == "suite_shop" && !needs(GUIDE) {
            continue;
        }
        let builtin = fixtures().join(format!("{builtin}.arena"));
        let net = fixtures().join(format!("{net}.arena"));
        assert_same(case, &compare_suite(case, &builtin, &net, &cwd));
    }
    // An http hook cannot reach a node behind an adapter: said plainly.
    let out = common::scratch("hook");
    let hook = common::suite(&fixtures().join("suite_hook_net.arena"), &cwd, &out);
    assert_eq!(hook.code, Some(1), "{}{}", hook.stdout, hook.stderr);
    assert!(
        hook.stdout.contains("'Probe' is reached through adapter Net: Arena sends it no HTTP requests of its own, so an http hook cannot reach it (use a shell hook)"),
        "{}",
        hook.stdout
    );
    let _ = std::fs::remove_dir_all(out);
}

#[test]
fn readiness_failures_end_the_same_way_through_the_net_adapter() {
    let _ports = serial();
    if !node() {
        return;
    }
    let scenario = probes().join("l01_ready.arena");
    let out = common::scratch("ready");
    for env in ["env_exits_early", "env_never_ready"] {
        let x = common::run(
            &scenario,
            &probes().join(format!("{env}.arena")),
            "3s",
            &out,
            &[],
        );
        let y = common::run(
            &scenario,
            &fixtures().join(format!("{env}.arena")),
            "3s",
            &out,
            &[],
        );
        assert_eq!(
            (x.code, y.code),
            (Some(2), Some(2)),
            "{env}\n{}{}\n{}{}",
            x.stdout,
            x.stderr,
            y.stdout,
            y.stderr
        );
        let said = |o: &common::Outcome| format!("{}{}", o.stdout, o.stderr);
        assert!(
            said(&x).contains("Probe did not become ready: "),
            "{}",
            said(&x)
        );
        assert!(
            said(&y).contains("Probe did not become ready: "),
            "{}",
            said(&y)
        );
        if env == "env_exits_early" {
            // The process's own failure is found by Arena in both cases: the same words.
            let reason = "the process exited with status 3; last output:\n  cannot bind port";
            assert!(
                said(&x).contains(reason) && said(&y).contains(reason),
                "{}\n{}",
                said(&x),
                said(&y)
            );
        } else {
            // A documented difference: the check that gave up is named (`GET …/health` vs `AwaitNode through …`).
            assert!(
                said(&y).contains("AwaitNode through adapter Net: "),
                "{}",
                said(&y)
            );
        }
    }
    // A reset the service refuses: the same load error (exit code 2) and the same words.
    let x = common::run(
        &scenario,
        &fixtures().join("env_bad_reset.arena"),
        "3s",
        &out,
        &[],
    );
    let y = common::run(
        &scenario,
        &fixtures().join("env_bad_reset_net.arena"),
        "3s",
        &out,
        &[],
    );
    assert_eq!(
        (x.code, y.code),
        (Some(2), Some(2)),
        "{}{}\n{}{}",
        x.stdout,
        x.stderr,
        y.stdout,
        y.stderr
    );
    let reason = "reset of Probe failed: status 404";
    let (x, y) = (
        format!("{}{}", x.stdout, x.stderr),
        format!("{}{}", y.stdout, y.stderr),
    );
    assert!(x.contains(reason) && y.contains(reason), "{x}\n{y}");
    let _ = std::fs::remove_dir_all(out);
}
