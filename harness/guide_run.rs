// Copyright (c) 2026 the Sarita project authors

//! Runs one scenario in virtual time from Rust code, as `sarita-arena-runner run <file>` does: load, check,
//! compile, run, read the report, the frames and the coverage. The User Guide's chapter 23 shows this file in full
//! (`tests/test_user_guide.rs` keeps the two equal). Run it with
//! `cargo run --example guide_run -- quickstart/retry.arena`. Exit code: 0 passed,
//! 1 failed, 2 the scenario could not be loaded or run.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sarita_arena::lang::{Duration, ImportResolver, analyze};
use sarita_arena::plan::compile;
use sarita_arena::run::{RunOptions, Runner, Xoshiro256StarStar};
use sarita_arena::trace::json_lines;

fn main() -> ExitCode {
    let Some(file) = std::env::args().nth(1) else {
        eprintln!("usage: guide_run <file.arena>");
        return ExitCode::from(2);
    };
    match run(Path::new(&file)) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("❌ {message}");
            ExitCode::from(2)
        }
    }
}

/// Runs `file` with seed 42 for 10 s of virtual time, prints what happened and returns whether it passed.
fn run(file: &Path) -> Result<bool, String> {
    // Parse the file and everything it imports; imports and mock files are relative to its folder.
    let file = std::path::absolute(file).map_err(|e| e.to_string())?;
    let folder = file.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let scenario = ImportResolver::new(vec![folder])
        .resolve_file(&file)
        .map_err(|e| e.to_string())?;
    // The load-time checks (chapter 5.8): an error stops here; warnings are worth showing.
    for warning in analyze(&scenario).map_err(|e| e.to_string())? {
        eprintln!("⚠️ {warning}");
    }
    // The plan is immutable: compile once, run it as often as you like.
    let plan = compile(&scenario).map_err(|e| e.to_string())?;
    let max_duration = Duration::parse_text("10s", true).ok_or("invalid duration")?;
    let options = RunOptions {
        seed: 42,
        max_duration: max_duration.to_virtual_time(),
        ..RunOptions::default()
    };
    // Every random decision of the run comes from this generator: the same seed gives the same run.
    let mut oracle = Xoshiro256StarStar::new(options.seed);
    let outcome = Runner::new(&plan, options)
        .run(&mut oracle)
        .map_err(|e| e.to_string())?;

    let report = &outcome.report;
    println!(
        "{}: {} after {} events",
        report.scenario_name,
        if report.is_success {
            "PASSED"
        } else {
            "FAILED"
        },
        report.total_events_processed
    );
    for failure in &report.failures {
        println!("{}", failure.compiler_style());
    }
    if let Some(coverage) = outcome.coverage.console_block("Coverage") {
        print!("{coverage}");
    }
    // What `--trace` writes: one JSON object per frame.
    let trace = json_lines(&outcome.frames);
    println!(
        "trace: {} frames, {} bytes",
        outcome.frames.len(),
        trace.len()
    );
    Ok(report.is_success)
}
