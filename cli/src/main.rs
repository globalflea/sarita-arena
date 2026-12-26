// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-runner`: the Rust port of the Sarita Arena command-line tool: runs in virtual time (`run`,
//! `run <folder>`, `sweep`, `explore`, `replay`, `fmt`), live runs (`run … --env`) and suites (`suite`) through the
//! `sarita-arena-live` crate, `contract show|catalogue|draft|check`, and `trace` and `filter` (filter expressions over
//! traces), `wire check` (descriptions of binary message formats), and `protocols` (the protocol packs a run can name). The demo answers "not supported yet" with exit code 2. Cargo features `live` (with `http`, `mqtt`; all default) bring live runs and suites; without `live`,
//! `run --env` and `suite` answer that they are not in this build, with exit code 2. Feature `serve` (not default)
//! brings `serve`, the runner as a local HTTP server.
//!
//! Exit codes follow the User Guide (chapter 16): 0 passed, 1 failed (`replay`: reproduced), 2 error or bad
//! usage. Every command rejects unknown options and missing values with exit code 2.

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod adapter_cmd;
#[cfg(feature = "adapter")]
mod adapter_nodes;
mod args;
mod batch;
mod batch_cmd;
mod batch_out;
mod catalogue_out;
mod contract_cmd;
mod explore_cmd;
mod files;
mod fmt_cmd;
mod load;
mod out;
mod protocols_cmd;
mod run_cmd;
mod serve_cmd;
mod suite_cmd;
mod trace_cmd;
mod usage;
mod wire_cmd;

use std::process::ExitCode;

use args::{Spec, UsageError, parse};
use out::{err, out};

/// Passed (or formatted).
pub const EXIT_PASSED: u8 = 0;
/// A scenario failed (`replay`: the failure reproduced; `explore`: a counterexample).
pub const EXIT_FAILED: u8 = 1;
/// An error: bad usage, a file that cannot be loaded or written, a refusal, an incomplete search.
pub const EXIT_ERROR: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(dispatch(&args))
}

/// What a virtual-only build says when asked for a live run or a suite (after `--env needs `, `suites need `).
#[cfg(not(feature = "live"))]
pub const NO_LIVE: &str = "live runs, which are not in this build of sarita-arena-runner (built without the Cargo feature `live`)";

/// Prints that `what` is not supported yet in the Rust tool and returns exit code 2.
pub fn not_supported(what: &str) -> u8 {
    err(&format!("❌ {what} is not supported yet in the Rust tool"));
    EXIT_ERROR
}

fn dispatch(args: &[String]) -> u8 {
    let Some((command, rest)) = args.split_first() else {
        out(usage::USAGE);
        return EXIT_PASSED;
    };
    let result = match command.as_str() {
        "-h" | "--help" | "help" => {
            out(usage::USAGE);
            return EXIT_PASSED;
        }
        "-V" | "--version" | "version" => {
            out(&format!(
                "sarita-arena-runner {} (Rust)",
                env!("CARGO_PKG_VERSION")
            ));
            return EXIT_PASSED;
        }
        "demo" => return not_supported(&format!("'{command}'")),
        "suite" => with_file(&suite_cmd::SPEC, rest, "a suite file", suite_cmd::run),
        "contract" => contract_cmd::run(rest),
        "adapter" => adapter_cmd::run(rest),
        "serve" => serve_cmd::run(rest),
        "wire" => wire_cmd::run(rest),
        "protocols" => protocols_cmd::run(rest),
        "run" => run(rest),
        "sweep" => with_file(
            &batch_cmd::SWEEP_SPEC,
            rest,
            "a scenario file",
            batch_cmd::sweep,
        ),
        "explore" => with_file(
            &explore_cmd::EXPLORE_SPEC,
            rest,
            "a scenario file",
            explore_cmd::run,
        ),
        "replay" => with_file(
            &explore_cmd::REPLAY_SPEC,
            rest,
            "a counterexample file",
            explore_cmd::replay_command,
        ),
        "trace" => with_file(
            &trace_cmd::TRACE_SPEC,
            rest,
            "a trace file",
            |file, parsed| Ok(trace_cmd::run(file, parsed)),
        ),
        "filter" => with_file(
            &trace_cmd::FILTER_SPEC,
            rest,
            "a filter expression",
            |expression, parsed| Ok(trace_cmd::filter(expression, parsed)),
        ),
        "fmt" => with_file(&fmt_cmd::SPEC, rest, "a scenario file", |file, parsed| {
            Ok(fmt_cmd::run(file, parsed))
        }),
        other if other.ends_with(".arena") || std::path::Path::new(other).is_file() => run(args),
        other => {
            err(&format!("❌ Unknown command or scenario: '{other}'"));
            err(usage::USAGE);
            return EXIT_ERROR;
        }
    };
    result.unwrap_or_else(|error| {
        err(&format!("❌ {error}"));
        err("   (sarita-arena-runner --help lists every command and option)");
        EXIT_ERROR
    })
}

fn with_file(
    spec: &Spec,
    args: &[String],
    what: &str,
    command: impl FnOnce(&str, &args::Parsed) -> Result<u8, UsageError>,
) -> Result<u8, UsageError> {
    let parsed = parse(spec, args)?;
    let file = parsed.single(spec.command, what)?.to_owned();
    command(&file, &parsed)
}

/// `run <file>` or `run <folder>`.
fn run(args: &[String]) -> Result<u8, UsageError> {
    // Find the target with every option of either form known, then parse strictly for the form it selects.
    const EITHER: Spec = Spec {
        command: "run",
        values: &[
            "--max-duration",
            "--seed",
            "--report",
            "--junit",
            "--trace",
            "--coverage",
            "--env",
            "--filter",
            "--workers",
            "--artifacts",
        ],
        flags: &[],
    };
    let target = parse(&EITHER, args)
        .ok()
        .and_then(|p| p.positional.first().cloned());
    let is_folder = target.is_some_and(|t| std::path::Path::new(&t).is_dir());
    if is_folder {
        with_file(
            &batch_cmd::FOLDER_SPEC,
            args,
            "a scenario file or folder",
            batch_cmd::folder,
        )
    } else {
        with_file(&run_cmd::SPEC, args, "a scenario file", run_cmd::run)
    }
}
