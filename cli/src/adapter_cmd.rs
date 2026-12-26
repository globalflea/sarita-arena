// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-runner adapter check <command | tls://host:port | tcp://host:port>`: checks a protocol
//! adapter without a run. The checks themselves are the
//! live crate's (`check_adapter`, feature `adapter`); this file parses the command line and prints the report. Exit
//! codes: 0 every step passed, 1 the adapter broke the protocol or did not answer in time, 2 bad usage, or the
//! adapter could not be started or reached.

use crate::args::{Spec, UsageError, parse};
use crate::out::{err, out};
use crate::{EXIT_ERROR, EXIT_PASSED};

/// What `adapter --help` prints.
pub const USAGE: &str = "Usage:
  sarita-arena-runner adapter check <command | tls://host:port | tcp://host:port> [options]

Checks a protocol adapter without a run. A command is started as an environment's
'start:' would start it; an address is connected to as 'connect:' would. Then: Describe, a short session
(Hello and Configure with the nodes of --config, or none), the Ping burst (the round trip), Reset and
AwaitNode for each real node if the adapter declares them, a quiet second (a Ping every 250 ms; what the
adapter sends on its own shows here), and Finish (Bye).

Options for 'adapter check':
  --config <nodes.json>  Nodes for Configure, e.g. { \"Line\": { \"role\": \"real\", \"config\": { \"status\": 202 } },
                         \"Dev1\": { \"role\": \"mock\" } } (role: real or mock; config: what the adapter is given)
  --timeout <time>       Limit for starting or connecting, for Ready and for each AwaitNode (default 10s)
  --idle <time>          How long the session stays open without traffic before Finish (default 1s; 0s: not)
  --token <token>        Token of a remote adapter; better in the environment variable ARENA_ADAPTER_TOKEN,
                         which keeps it out of the process list
  --ca <file.pem>        Certificate authority to trust for a tls:// address (besides the system's)
Exit codes for 'adapter check': 0 every step passed, 1 the adapter broke the protocol or did not answer in
time, 2 bad usage, or the adapter could not be started or reached

Related: 'run --env' and 'suite' take --adapter-log <file.log>, which writes every message
of every adapter session, one line each with time, adapter and direction (tokens redacted).";

/// The options of `adapter check`.
pub const SPEC: Spec = Spec {
    command: "adapter check",
    values: &["--config", "--timeout", "--idle", "--token", "--ca"],
    flags: &[],
};

/// `adapter …`.
pub fn run(args: &[String]) -> Result<u8, UsageError> {
    match args.split_first() {
        Some((help, _)) if matches!(help.as_str(), "--help" | "-h" | "help") => {
            out(USAGE);
            Ok(EXIT_PASSED)
        }
        Some((check, rest)) if check == "check" => {
            let parsed = parse(&SPEC, rest)?;
            let target = parsed
                .single("adapter check", "an adapter command or address")?
                .to_owned();
            check_command(&target, &parsed)
        }
        Some((other, _)) => Err(UsageError::Arguments(format!(
            "Unknown subcommand for 'adapter': {other} (sarita-arena-runner adapter --help)"
        ))),
        None => {
            err(USAGE);
            Ok(EXIT_ERROR)
        }
    }
}

#[cfg(not(feature = "adapter"))]
fn check_command(_target: &str, _parsed: &crate::args::Parsed) -> Result<u8, UsageError> {
    err(
        "❌ adapter check needs adapter links, which are not in this build of sarita-arena-runner (built without the Cargo feature `adapter`)",
    );
    Ok(EXIT_ERROR)
}

#[cfg(feature = "adapter")]
fn check_command(target: &str, parsed: &crate::args::Parsed) -> Result<u8, UsageError> {
    use sarita_arena_live::env::Secret;
    use sarita_arena_live::{CheckOutcome, CheckSettings, LiveRuntime, check_adapter};

    let timeout = parsed.duration(
        "--timeout",
        sarita_arena::VirtualTime::from_ticks(10_000_000_000),
    )?;
    let idle = parsed.duration(
        "--idle",
        sarita_arena::VirtualTime::from_ticks(1_000_000_000),
    )?;
    let nodes = match parsed.value("--config") {
        Some(path) => match crate::adapter_nodes::load(path) {
            Ok(nodes) => nodes,
            Err(problem) => {
                err(&format!("❌ {problem}"));
                return Ok(EXIT_ERROR);
            }
        },
        None => Vec::new(),
    };
    let token = parsed
        .value("--token")
        .map(str::to_owned)
        .or_else(|| {
            std::env::var("ARENA_ADAPTER_TOKEN")
                .ok()
                .filter(|t| !t.is_empty())
        })
        .unwrap_or_default();
    let settings = CheckSettings {
        target: target.to_owned(),
        token: Secret::new(token),
        ca: parsed.value("--ca").map(std::path::PathBuf::from),
        nodes,
        timeout: std::time::Duration::from_nanos(timeout.ticks()),
        idle: std::time::Duration::from_nanos(idle.ticks()),
    };
    let report = LiveRuntime::new()
        .and_then(LiveRuntime::with_interrupts)
        .map_err(|error| error.to_string())
        .and_then(|runtime| check_adapter(&runtime, &settings));
    let report = match report {
        Ok(report) => report,
        Err(error) => {
            err(&format!("❌ {error}"));
            return Ok(EXIT_ERROR);
        }
    };
    out(&format!("Checking adapter {target}"));
    for step in &report.steps {
        let mark = match step.outcome {
            CheckOutcome::Passed => "✅",
            CheckOutcome::Failed => "❌",
            CheckOutcome::Skipped => "⏭️ ",
        };
        let label = format!("{}:", step.name);
        out(&format!("   {mark} {label:<15}{}", step.detail));
    }
    if !report.log.is_empty() {
        let lines = report.log.len();
        let plural = if lines == 1 { "" } else { "s" };
        out(&format!("   • Adapter log ({lines} line{plural}):"));
        for line in report.log.iter().take(40) {
            out(&format!("     | {line}"));
        }
    }
    let (verdict, code) = if !report.reached {
        (
            "❌ The adapter could not be started or reached.",
            EXIT_ERROR,
        )
    } else if report.passed() {
        ("✅ The adapter passed every check.", EXIT_PASSED)
    } else {
        ("❌ The adapter failed the check.", crate::EXIT_FAILED)
    };
    out(verdict);
    Ok(code)
}
