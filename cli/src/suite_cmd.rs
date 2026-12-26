// Copyright (c) 2026 the Sarita project authors

//! `suite <suite.arena> [--junit F.xml] [--retries N] [--fail-on-flaky] [--max-duration T] [--seed N]` (guide
//! 16.4, chapter 19), and `--adapter-log F` (Rust tool only: the messages of every adapter session). Exit codes: 0 passed (flaky included unless `--fail-on-flaky`), 1 scenario failures, 2 a
//! setup or hook failure, a suite that cannot start, or a JUnit file that cannot be written.

#[cfg(feature = "live")]
use std::path::Path;

#[cfg(feature = "live")]
use sarita_arena_live::LiveRuntime;
#[cfg(feature = "live")]
use sarita_arena_live::suite::{SuiteFile, SuiteOptions, run_suite};

use crate::EXIT_ERROR;
use crate::args::{Parsed, Spec, UsageError};
#[cfg(feature = "live")]
use crate::load::absolute;
use crate::out::out;
#[cfg(feature = "live")]
use crate::out::write_atomically;

/// The options of `suite`.
pub const SPEC: Spec = Spec {
    command: "suite",
    values: &[
        "--junit",
        "--retries",
        "--seed",
        "--max-duration",
        "--adapter-log",
        "--protocols",
    ],
    flags: &["--fail-on-flaky"],
};

#[cfg(feature = "live")]
const RULE: &str = "==================================================================";

/// A virtual-only build has no suites (their runner, hooks and UUTs are in the live crate): exit code 2.
#[cfg(not(feature = "live"))]
pub fn run(_file: &str, _parsed: &Parsed) -> Result<u8, UsageError> {
    out(&format!("❌ Suite error: suites need {}", crate::NO_LIVE));
    Ok(EXIT_ERROR)
}

/// Runs the suite in `file`.
#[cfg(feature = "live")]
pub fn run(file: &str, parsed: &Parsed) -> Result<u8, UsageError> {
    let retries = match parsed.value("--retries") {
        None => None,
        Some(_) => Some(parsed.number("--retries", 0u32, "a whole number", |_| true)?),
    };
    let max_duration = match parsed.value("--max-duration") {
        None => None,
        Some(_) => Some(parsed.duration("--max-duration", crate::run_cmd::DEFAULT_DURATION)?),
    };
    let seed = match parsed.value("--seed") {
        None => None,
        Some(_) => Some(parsed.seed("--seed", 42)?),
    };
    let options = SuiteOptions {
        retries,
        fail_on_flaky: parsed.flag("--fail-on-flaky"),
        max_duration,
        seed,
        protocols: parsed.paths("--protocols"),
        ..SuiteOptions::default()
    };
    let junit = parsed.value("--junit");
    let suite = match SuiteFile::load(&absolute(file)) {
        Ok(suite) => suite,
        Err(error) => {
            out(&format!("❌ Suite error: {error}"));
            return Ok(EXIT_ERROR);
        }
    };
    out(&format!("🏟️ Sarita Arena suite '{}'", suite.suite.name));
    out(RULE);
    // Arena interrupted (Ctrl-C, SIGTERM, SIGHUP) stops the UUTs and hooks it started, then exits as the signal
    // would have.
    let runtime = match LiveRuntime::new()
        .and_then(LiveRuntime::with_interrupts)
        .map_err(|e| e.to_string())
        .and_then(|r| crate::run_cmd::with_adapter_log(r, parsed.value("--adapter-log")))
    {
        Ok(runtime) => runtime,
        Err(error) => {
            out(&format!("❌ Suite error: {error}"));
            return Ok(EXIT_ERROR);
        }
    };
    let mut say = |line: &str| out(line);
    let result = match run_suite(&suite, &options, &runtime, &mut say) {
        Ok(result) => result,
        Err(error) => {
            out(&format!("❌ Suite error: {error}"));
            return Ok(EXIT_ERROR);
        }
    };
    drop(runtime);
    out(RULE);
    let passed = result
        .entries
        .iter()
        .filter(|e| e.report.is_success && !e.is_flaky())
        .count();
    let flaky = result.entries.iter().filter(|e| e.is_flaky()).count();
    let failed = result
        .entries
        .iter()
        .filter(|e| !e.report.is_success)
        .count();
    out(&format!(
        "📊 {} scenarios: {passed} passed, {flaky} flaky, {failed} failed",
        result.entries.len()
    ));
    for failure in &result.setup_failures {
        out(&format!("❌ {failure}"));
    }
    if let Some(junit) = junit
        && let Err(error) = write_atomically(Path::new(junit), &result.junit())
    {
        out(&format!(
            "⚠️ Could not write JUnit report to '{junit}': {error}"
        ));
        return Ok(EXIT_ERROR);
    }
    Ok(result.exit_code())
}
