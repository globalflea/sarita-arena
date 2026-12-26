// Copyright (c) 2026 the Sarita project authors

//! The adapter protocol is language-neutral: the Node adapter of `adapters/examples/node-echo` (plain JavaScript,
//! loaded from the same `.proto`) carries a scenario and passes `adapter check`. Skipped when Node or the example's
//! npm packages are missing (`npm ci` in that folder; `Tools/ci.sh` does it), unless `ARENA_CI_STRICT=1`.

#![cfg(feature = "adapter")]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The example's folder, when it can run here.
fn example() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../adapters/examples/node-echo");
    let node = std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|d| Path::new(d).join("node").is_file());
    let packages = ["@grpc/grpc-js", "@grpc/proto-loader"]
        .iter()
        .all(|p| dir.join("node_modules").join(p).is_dir());
    if node && packages {
        return Some(dir);
    }
    let missing = if node {
        "its npm packages (npm ci in adapters/examples/node-echo)"
    } else {
        "node"
    };
    assert!(
        std::env::var("ARENA_CI_STRICT").as_deref() != Ok("1"),
        "ARENA_CI_STRICT=1 and the Node adapter cannot run: missing {missing}"
    );
    eprintln!("skipped: the Node adapter needs {missing}");
    None
}

fn tool(args: &[&str], dir: &Path) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.code(), text)
}

#[test]
fn a_scenario_runs_through_the_node_adapter_and_it_passes_adapter_check() {
    let Some(dir) = example() else { return };
    let (code, text) = tool(
        &[
            "run",
            "echo.arena",
            "--env",
            "env.arena",
            "--max-duration",
            "1500ms",
        ],
        &dir,
    );
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("• Adapter:         Js (node-echo 1.0.0, socket in "),
        "{text}"
    );
    assert!(text.contains("Panel: rules 1/1 fired"), "{text}");
    let (code, text) = tool(
        &[
            "adapter",
            "check",
            "node adapter.js",
            "--config",
            "nodes.json",
        ],
        &dir,
    );
    assert_eq!(code, Some(0), "{text}");
    for step in [
        "✅ Describe:      node-echo 1.0.0, protocol v1.0, capabilities: REQUESTS EVENTS",
        "✅ Session start: Welcome from node-echo 1.0.0, Ready for 2 nodes (Line at node-echo://Line, Panel at node-echo://Panel)",
        "⏭️  Reset:         RESET not declared",
        "✅ Finish:        Bye",
        "✅ Stop:          ended on SIGTERM",
    ] {
        assert!(text.contains(step), "{step}\n{text}");
    }
}
