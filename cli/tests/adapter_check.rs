// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-runner adapter check`: the echo adapter passes every step; each misbehaving mode fails the step
//! where it breaks the protocol, within a bound; a build without the feature `adapter` refuses the command (remote
//! adapters: `adapter_check_remote.rs`). Exit codes: 0 passed, 1 the adapter failed, 2 usage, start or connect errors.

use std::process::Command;
use std::time::{Duration, Instant};

/// Exit code, everything printed, and how long it took.
fn tool(args: &[&str], token: Option<&str>) -> (Option<i32>, String, Duration) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"));
    command.args(args).env_remove("ARENA_ADAPTER_TOKEN");
    if let Some(token) = token {
        command.env("ARENA_ADAPTER_TOKEN", token);
    }
    let started = Instant::now();
    let output = command.output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.code(), text, started.elapsed())
}

#[cfg(not(feature = "adapter"))]
#[test]
fn a_build_without_adapters_refuses_the_command() {
    let (code, text, _) = tool(&["adapter", "check", "x"], None);
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("adapter check needs adapter links, which are not in this build of sarita-arena-runner (built without the Cargo feature `adapter`)"),
        "{text}"
    );
    let (code, text, _) = tool(&["adapter", "--help"], None);
    assert_eq!(code, Some(0), "{text}");
}

#[cfg(feature = "adapter")]
mod with_adapters {
    use super::*;
    use std::path::{Path, PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("arena-adapter-check-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A test adapter program next to the tool (built by `cargo test --workspace`).
    fn program(name: &str) -> String {
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_sarita-arena-runner"));
        let path = exe.parent().unwrap().join(name);
        assert!(
            path.is_file(),
            "{} is missing: cargo build -p sarita-arena-test-adapters",
            path.display()
        );
        path.display().to_string()
    }

    fn nodes(dir: &Path) -> String {
        let path = dir.join("nodes.json");
        std::fs::write(&path, r#"{ "Line": { "role": "real", "config": { "status": 202 } }, "Dev1": { "role": "mock" } }"#).unwrap();
        path.display().to_string()
    }

    #[test]
    fn the_echo_adapter_passes_every_step() {
        let dir = scratch("echo");
        let (code, text, took) = tool(
            &[
                "adapter",
                "check",
                &program("echo-adapter"),
                "--config",
                &nodes(&dir),
            ],
            None,
        );
        assert_eq!(code, Some(0), "{text}");
        for step in [
            "✅ Start:",
            "✅ Describe:      echo-adapter 0.1.0, protocol v1.0, capabilities: REQUESTS EVENTS DISCONNECT BINARY RESET AWAIT",
            "✅ Session start: Welcome from echo-adapter 0.1.0, Ready for 2 nodes (Dev1 at echo://Dev1, Line at echo://Line)",
            "✅ Clock:         round trip",
            "✅ Reset:         ResetDone for Line",
            "✅ AwaitNode:     Reachable for Line",
            "✅ Finish:        Bye",
            "✅ Stop:          ended on SIGTERM",
            "✅ The adapter passed every check.",
        ] {
            assert!(text.contains(step), "{step}\n{text}");
        }
        // About 1.5 s on an idle machine (the quiet second); the bound only catches a hang, not a slow machine.
        assert!(took < Duration::from_secs(15), "{took:?}");
        let (code, text, _) = tool(&["adapter", "check", &program("echo-adapter")], None);
        assert_eq!(code, Some(0), "{text}");
        assert!(
            text.contains("⏭️  Reset:         no real node (name one with --config)"),
            "{text}"
        );
    }

    #[test]
    fn each_misbehaving_mode_fails_the_step_where_it_breaks_the_protocol_within_a_bound() {
        let dir = scratch("modes");
        let config = nodes(&dir);
        // `limit`: seconds the step needs on an idle machine (the start limit, a 5 s TERM, the quiet second); the
        // check must end within it plus 10 s for a busy machine. Only `no-socket` is about the start limit (1 s):
        // the others get 5 s to create their socket, so `silent` fails at Hello whatever the machine's load.
        for (mode, exit, step, limit) in [
            (
                "no-socket",
                2,
                "❌ Start:         its socket did not appear in time (startTimeout)",
                5,
            ),
            (
                "silent",
                1,
                "❌ Session start: no answer to Hello in time (startTimeout)",
                6,
            ),
            (
                "refuse",
                1,
                "❌ Session start: refused the session: not today",
                5,
            ),
            (
                "fail-configure",
                1,
                "❌ Session start: failed: Dev1: the device does not answer",
                5,
            ),
            (
                "no-pong",
                1,
                "❌ Clock:         no Pong for 5 pings within 500 ms",
                5,
            ),
            (
                "garbage",
                1,
                "❌ Idle:          the link failed: failed to decode Protobuf message",
                5,
            ),
            (
                "bad-seq",
                1,
                "❌ Idle:          message out of order: seq 1 where",
                5,
            ),
            (
                "unknown-id",
                1,
                "❌ Idle:          sent Response where nothing was due",
                5,
            ),
            (
                "flood",
                1,
                "❌ Idle:          flooding: more than 10000 messages in one second",
                5,
            ),
            ("die", 1, "❌ Idle:          the link failed", 5),
            ("no-bye", 1, "❌ Finish:        no Bye", 5),
            (
                "ignore-term",
                1,
                "❌ Stop:          did not end within 5 s of SIGTERM: killed",
                10,
            ),
            ("freeze", 1, "❌ Idle:          1 s quiet: ", 15),
        ] {
            let command = format!("{} --mode {mode}", program("misbehaving-adapter"));
            let start = if mode == "no-socket" { "1s" } else { "5s" };
            let (code, text, took) = tool(
                &[
                    "adapter",
                    "check",
                    &command,
                    "--config",
                    &config,
                    "--timeout",
                    start,
                ],
                None,
            );
            assert_eq!(code, Some(exit), "{mode}: {text}");
            assert!(text.contains(step), "{mode}: {step}\n{text}");
            assert!(took < Duration::from_secs(limit + 10), "{mode}: {took:?}");
        }
    }

    #[test]
    fn bad_usage_is_exit_code_2() {
        let dir = scratch("usage");
        let (code, text, _) = tool(&["adapter"], None);
        assert_eq!(code, Some(2));
        assert!(text.contains(
            "sarita-arena-runner adapter check <command | tls://host:port | tcp://host:port>"
        ));
        let (code, _, _) = tool(&["adapter", "check"], None);
        assert_eq!(code, Some(2));
        let (code, text, _) = tool(&["adapter", "check", "tcp://10.0.0.1:7400"], None);
        assert_eq!(code, Some(2));
        assert!(
            text.contains("plain `tcp://` is only allowed to a loopback address"),
            "{text}"
        );
        let (code, text, _) = tool(&["adapter", "check", "x", "--token", "t"], None);
        assert_eq!(
            (
                code,
                text.contains("--token and --ca are for a tls:// or tcp:// address")
            ),
            (Some(2), true),
            "{text}"
        );
        let bad = dir.join("bad.json");
        std::fs::write(&bad, r#"{ "Line": { "role": "device" } }"#).unwrap();
        let (code, text, _) = tool(
            &["adapter", "check", "x", "--config", bad.to_str().unwrap()],
            None,
        );
        assert_eq!(code, Some(2));
        assert!(
            text.contains("the role of Line must be \"real\" or \"mock\""),
            "{text}"
        );
    }
}
