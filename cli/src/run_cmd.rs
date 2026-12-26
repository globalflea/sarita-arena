// Copyright (c) 2026 the Sarita project authors

//! `run <file.arena>`: one scenario in virtual time, or with `--env` against real nodes in real time.

use std::path::Path;

use sarita_arena::VirtualTime;
use sarita_arena::plan::Plan;
use sarita_arena::report::{JUnitEntry, Report, junit_xml, rerun_line, swift_json};
use sarita_arena::run::{RunOptions, RunOutcome, Runner};
use sarita_arena::trace::json_lines;
#[cfg(feature = "live")]
use sarita_arena_live::{EnvironmentFile, LiveRuntime, LiveSettings, ReservedPorts, run_live};
use sarita_sim::Xoshiro256StarStar;

use crate::args::{Parsed, Spec, UsageError, invalid};
use crate::load::{absolute, check, compiled, counts, file_name, resolve};
use crate::out::{Console, display, out, out_raw, write_atomically};
use crate::{EXIT_ERROR, EXIT_FAILED, EXIT_PASSED};

/// The options of `run <file>`.
pub const SPEC: Spec = Spec {
    command: "run",
    values: &[
        "--max-duration",
        "--seed",
        "--report",
        "--junit",
        "--trace",
        "--coverage",
        "--env",
        "--adapter-log",
        "--protocols",
    ],
    flags: &[],
};

/// The default run length, 10 s.
pub const DEFAULT_DURATION: VirtualTime = VirtualTime::from_ticks(10_000_000_000);

struct Options {
    max_duration: VirtualTime,
    seed: u64,
    json: bool,
    junit: Option<String>,
    trace: Option<String>,
    coverage: Option<String>,
    env: Option<String>,
    adapter_log: Option<String>,
    protocols: Vec<std::path::PathBuf>,
}

fn options(parsed: &Parsed) -> Result<Options, UsageError> {
    let json = match parsed.value("--report").map(str::to_lowercase).as_deref() {
        None | Some("console") => false,
        Some("json") => true,
        Some(_) => {
            let value = parsed.value("--report").unwrap_or_default();
            return Err(invalid("--report", value, "console or json"));
        }
    };
    Ok(Options {
        max_duration: parsed.duration("--max-duration", DEFAULT_DURATION)?,
        seed: parsed.seed("--seed", 42)?,
        json,
        junit: parsed.value("--junit").map(str::to_owned),
        trace: parsed.value("--trace").map(str::to_owned),
        coverage: parsed.value("--coverage").map(str::to_owned),
        env: parsed.value("--env").map(str::to_owned),
        adapter_log: parsed.value("--adapter-log").map(str::to_owned),
        protocols: parsed.paths("--protocols"),
    })
}

/// Runs `file` with `parsed` options. Exit codes: 0 passed, 1 failed, 2 load error, bad options, or an output
/// file that could not be written.
pub fn run(file: &str, parsed: &Parsed) -> Result<u8, UsageError> {
    let options = options(parsed)?;
    let console = Console { json: options.json };
    let path = absolute(file);
    if !path.is_file() {
        console.say(&format!("❌ Error: Scenario file not found at '{file}'"));
        return Ok(EXIT_ERROR);
    }
    console.say(&format!(
        "🏟️ Sarita Arena: Executing Scenario '{}'",
        file_name(&path)
    ));
    console.say("==================================================================");
    match execute(&path, &options, console) {
        Ok(outcome) => Ok(finish(file, &outcome, &options, console)),
        Err(error) => {
            console.say(&format!("\n❌ Scenario Execution Error: {error}"));
            if options.json {
                let document = serde_json::json!({ "status": "ERROR", "error": error });
                out(&swift_json::pretty(&document));
            }
            if let Some(junit) = &options.junit {
                let aborted = Report::aborted(file_name(&path), error);
                write_junit(&[JUnitEntry::new(file, &aborted)], junit, console);
            }
            Ok(EXIT_ERROR)
        }
    }
}

fn execute(path: &Path, options: &Options, console: Console) -> Result<RunOutcome, String> {
    console.say("1. Resolving scenario & dependencies...");
    let scenario = resolve(path)?;
    let (nodes, links, mocks, rules) = counts(&scenario);
    console.say(&format!("   • Scenario Name:  {}", scenario.name));
    console.say(&format!("   • Nodes Defined:  {nodes}"));
    console.say(&format!("   • Links Active:   {links}"));
    console.say(&format!("   • Mocks Defined:  {mocks}"));
    console.say(&format!("   • Rules Compiled: {rules}"));
    console.say("2. Performing static semantic validation...");
    let warnings = check(&scenario)?;
    console.say("   • Validation:     PASSED (Zero reference errors)");
    for warning in warnings {
        console.say(&format!("   ⚠️ {}", display(&warning.to_string())));
    }
    console.say("3. Compiling virtual simulation plan...");
    let plan = compiled(&scenario)?;
    console.say("   • Mesh topology, barriers, and blackboard initialized.");
    if let Some(env) = &options.env {
        return live(&plan, env, options, console);
    }
    if let Some(refusal) = plan.live_only_refusal("a run without --env") {
        return Err(refusal);
    }
    if options.adapter_log.is_some() {
        return Err("--adapter-log needs a live run (--env)".into());
    }
    if !options.protocols.is_empty() {
        return Err("--protocols needs a live run (--env)".into());
    }
    console.say(&format!(
        "4. Executing scenario on SimulationClock (limit: {})...",
        options.max_duration.clock_string()
    ));
    let run_options = RunOptions {
        seed: options.seed,
        max_duration: options.max_duration,
        ..RunOptions::default()
    };
    let mut oracle = Xoshiro256StarStar::new(options.seed);
    Runner::new(&plan, run_options)
        .run(&mut oracle)
        .map_err(|e| e.to_string())
}

/// A live run: the environment's real nodes, mocks on real listeners or a broker, wall-clock time. Arena
/// interrupted (Ctrl-C, SIGTERM, SIGHUP) stops what it started, then exits as the signal would have.
#[cfg(feature = "live")]
fn live(plan: &Plan, env: &str, options: &Options, console: Console) -> Result<RunOutcome, String> {
    let mut environment = EnvironmentFile::load(&absolute(env)).map_err(|e| e.to_string())?;
    environment.protocols.clone_from(&options.protocols);
    console.say(&format!(
        "4. Live run in environment '{}' (real time, limit: {})...",
        environment.environment.name,
        options.max_duration.clock_string()
    ));
    let runtime = LiveRuntime::new()
        .and_then(LiveRuntime::with_interrupts)
        .map_err(|e| e.to_string())?;
    let runtime = with_adapter_log(runtime, options.adapter_log.as_deref())?;
    let settings = LiveSettings {
        seed: options.seed,
        max_duration: options.max_duration,
    };
    let mut say = |line: &str| console.say(line);
    let reserved = ReservedPorts::default();
    run_live(
        &runtime,
        plan,
        &environment,
        settings,
        None,
        &reserved,
        &mut say,
    )
    .map_err(|e| e.to_string())
}

/// `--adapter-log <file>`: every adapter session's messages written to `file` (a build without the feature
/// `adapter` refuses it, naming the feature).
#[cfg(feature = "live")]
pub fn with_adapter_log(runtime: LiveRuntime, path: Option<&str>) -> Result<LiveRuntime, String> {
    let Some(path) = path else {
        return Ok(runtime);
    };
    #[cfg(feature = "adapter")]
    {
        runtime
            .with_adapter_log(&absolute(path))
            .map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "adapter"))]
    {
        drop(runtime);
        let _ = path;
        Err(format!(
            "--adapter-log needs {}",
            sarita_arena_live::LiveError::not_in_build("adapter links", "adapter")
        ))
    }
}

/// A virtual-only build has no live runs: an error, so the run ends with exit code 2 like any other that cannot start.
#[cfg(not(feature = "live"))]
fn live(_: &Plan, _: &str, _: &Options, _: Console) -> Result<RunOutcome, String> {
    Err(format!("--env needs {}", crate::NO_LIVE))
}

fn finish(file: &str, outcome: &RunOutcome, options: &Options, console: Console) -> u8 {
    let report = &outcome.report;
    if options.json {
        out(&report.to_json_text());
    } else {
        out_raw(&report.console_text());
    }
    let mut written = true;
    if let Some(trace) = &options.trace
        && let Err(error) = write_atomically(Path::new(trace), &json_lines(&outcome.frames))
    {
        console.say(&format!(
            "⚠️ Could not write the trace to '{trace}': {error}"
        ));
        written = false;
    }
    if let Some(junit) = &options.junit {
        written &= write_junit(&[JUnitEntry::new(file, report)], junit, console);
    }
    if !options.json
        && let Some(block) = outcome.coverage.console_block("Coverage")
    {
        console.say(block.trim_end_matches('\n'));
    }
    if let Some(path) = &options.coverage
        && let Err(error) = write_atomically(Path::new(path), &outcome.coverage.to_json_text())
    {
        console.say(&format!("⚠️ Could not write coverage to '{path}': {error}"));
        written = false;
    }
    if !report.is_success && !options.json {
        console.say(&rerun_line(file, options.seed));
    }
    if !written {
        EXIT_ERROR
    } else if report.is_success {
        EXIT_PASSED
    } else {
        EXIT_FAILED
    }
}

/// Writes a JUnit file; a failure is reported and returns `false`.
pub fn write_junit(entries: &[JUnitEntry<'_>], path: &str, console: Console) -> bool {
    match write_atomically(Path::new(path), &junit_xml(entries, "Sarita Arena", false)) {
        Ok(()) => true,
        Err(error) => {
            console.say(&format!(
                "⚠️ Could not write JUnit report to '{path}': {error}"
            ));
            false
        }
    }
}
