// Copyright (c) 2026 the Sarita project authors

//! A `uut` Arena did not start, stopped and started by the scenario through its `stop:` and `startAgain:` commands, and
//! the load errors of the `uut` properties and actions for them. The commands run
//! only from an environment file inside the current directory, so this binary moves into a folder of its own once,
//! before any test runs in it.

// Unix only: kills leftover processes with nix.
// To sort for the Windows test job.
#![cfg(unix)]
#![cfg(feature = "http")]

mod common;

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::node_available;
use common::restart::{Bench, payloads};

/// The folder every test of this binary runs in.
fn root() -> &'static PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = common::temp_dir("commands");
        std::env::set_current_dir(&root).unwrap();
        root
    })
}

const STOP: &str = "pid=$(sed -n 's/^start //p' state.txt | tail -1); echo \"stopping $pid\"; kill $pid; \
    while kill -0 $pid 2>/dev/null; do sleep 0.05; done";
const START_AGAIN: &str = "node service.mjs > service.log 2>&1 & echo started again";

fn uut(bench: &Bench, extra: &str) -> String {
    format!(
        r#"uut Service {{ protocol: "http"; url: "http://127.0.0.1:{port}"; cwd: "."; env {{ PORT: "{port}"; STATE_FILE: "{state}"; PANEL_URL: "${{Panel.url}}"; }} ready: "GET /health"; readyTimeout: 10s; logs: capture; {extra} }}"#,
        port = bench.port,
        state = bench.state.display()
    )
}

#[test]
fn a_uut_arena_did_not_start_is_stopped_and_started_again_by_its_commands() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("c4", Some(root()));
    std::fs::write(bench.dir.join("stop.sh"), STOP).unwrap();
    std::fs::write(bench.dir.join("start.sh"), START_AGAIN).unwrap();
    let first = Command::new("node")
        .arg("service.mjs")
        .current_dir(&bench.dir)
        .env("PORT", bench.port.to_string())
        .env("STATE_FILE", &bench.state)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Collected at once when it ends, so `stop.sh` does not wait for a zombie.
    let mut first = first;
    let reaper = std::thread::spawn(move || first.wait());
    let deadline = Instant::now() + Duration::from_secs(10);
    while common::http("GET", bench.port, "/health", None, &[]).is_none()
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    let env = bench.environment(&uut(
        &bench,
        r#"stop: "sh stop.sh"; startAgain: "sh start.sh";"#,
    ));
    let scenario = r#"scenario "Commands" {
    topology { node Tester: "client"; node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 500ms then chaos crash Service restart after 500ms; expect delivery Service -> *: "UUT_READY" within 6s; }
    rule Down { at 700ms then emit Tester -> Service: "GET" path "/state" as down;
        expect response down within 500ms { status == 599; body.error == "node stopped by the scenario"; }; }
    rule Up { at 4s then emit Tester -> Service: "GET" path "/state" as up; expect response up within 1s { status == 200; }; }
}"#;
    let outcome = bench.try_run(scenario, &env, 5000).0;
    // Whatever happened, nothing this test started is left running, and the reaper ends.
    let starts = bench.pids("start ");
    for pid in &starts {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(*pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
    let _ = reaper.join();
    let outcome = outcome.unwrap();
    let shown: Vec<String> = outcome
        .frames
        .iter()
        .filter(|f| !["DELIVERED", "POST", "RESPONSE"].contains(&f.event_type.as_str()))
        .map(|f| {
            format!(
                "{} {} {} {}",
                f.timestamp.clock_string(),
                f.source_node,
                f.event_type,
                f.payload
            )
        })
        .collect();
    assert!(
        outcome.report.is_success,
        "{:?}\n{shown:#?}",
        common::failures(&outcome)
    );
    assert_eq!(starts.len(), 2, "{:?}", bench.lines());
    let stopped = payloads(&outcome, "UUT_STOPPED");
    assert_eq!(stopped.len(), 1);
    assert!(
        stopped[0].starts_with(
            r#"{"action":"crash","command":"stop","exitCode":0,"exitSignal":null,"took":"#
        ),
        "{}",
        stopped[0]
    );
    let logs = payloads(&outcome, "UUT_LOG");
    assert!(
        logs.contains(&format!("stopping {}", starts[0])),
        "{logs:?}"
    );
    assert!(logs.contains(&"started again".to_owned()), "{logs:?}");
    let ready = payloads(&outcome, "UUT_READY");
    assert!(ready.len() == 1 && !ready[0].contains("pid"), "{ready:?}");
    assert!(bench.nothing_left());
}

/// The error of a live run of `scenario` against `env`, from a bench under the root (or the temporary folder).
fn error(scenario: &str, env_uut: &str, inside: bool) -> String {
    let bench = Bench::new("errors", inside.then(|| root().as_path()));
    let _ = root();
    let env = bench.environment(&uut(&bench, env_uut));
    match bench.try_run(scenario, &env, 500).0 {
        Ok(_) => panic!("{env_uut}: no error"),
        Err(error) => error.to_string(),
    }
}

const CRASH: &str = r#"scenario "S" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 100ms then chaos crash Service; }
}"#;

#[test]
fn the_load_errors_say_what_to_add_or_remove() {
    let message = error(CRASH, "", true);
    assert!(
        message.ends_with(
            "scenario.arena:3:31: chaos crash Service: Arena did not start uut Service, so it cannot stop or start it; \
             give it `start:` (Arena starts it), or `stop:` and `startAgain:` commands"
        ),
        "{message}"
    );
    let both = error(
        CRASH,
        r#"start: "node service.mjs"; startAgain: "x";"#,
        true,
    );
    assert!(both.ends_with("uut Service: `stop:` and `startAgain:` are for a uut Arena does not start; with `start:`, Arena stops its process group itself and starts it again with the same command"), "{both}");
    let alone = error(CRASH, r#"stop: "x";"#, true);
    assert!(
        alone.ends_with("uut Service: `stop:` and `startAgain:` go together"),
        "{alone}"
    );
    let exit = error(CRASH, r#"start: "node service.mjs"; exit: maybe;"#, true);
    assert!(exit.ends_with("invalid exit 'maybe'"), "{exit}");
    let no_start = error(CRASH, "exit: fail;", true);
    assert!(
        no_start.ends_with(
            "uut Service: `exit:` is about a process Arena starts; this uut has no `start:`"
        ),
        "{no_start}"
    );
    let outside = error(CRASH, r#"stop: "x"; startAgain: "y";"#, false);
    assert!(
        outside.contains("only from an environment file inside the current directory"),
        "{outside}"
    );
}
