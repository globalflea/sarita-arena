// Copyright (c) 2026 the Sarita project authors

//! Runs one scenario in virtual time, as `sarita-arena-runner run <file> --report json` does:
//!
//! ```text
//! cargo run --example run_scenario -- <file.arena> [--seed N] [--max-duration 10s] [--trace out.jsonl]
//!     [--coverage coverage.json]
//! ```
//!
//! The report goes to stdout as JSON, the trace to `--trace` as JSON Lines, the mocks' coverage to `--coverage`. Exit code: 0 passed, 1 failed, 2 the
//! scenario could not be loaded or compiled (an `{"status": "ERROR", "error": …}` document on stdout).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sarita_arena::VirtualTime;
use sarita_arena::lang::{Duration, ImportResolver, analyze};
use sarita_arena::plan::compile;
use sarita_arena::run::{RunOptions, Runner};
use sarita_arena::trace::json_lines;
use sarita_sim::Xoshiro256StarStar;

struct Arguments {
    file: PathBuf,
    seed: u64,
    max_duration: VirtualTime,
    trace: Option<PathBuf>,
    coverage: Option<PathBuf>,
}

fn arguments() -> Result<Arguments, String> {
    let mut args = std::env::args().skip(1);
    let mut file = None;
    let mut seed = 42;
    let mut max_duration = VirtualTime::from_ticks(10_000_000_000);
    let mut trace = None;
    let mut coverage = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seed" => {
                let text = args.next().ok_or("--seed needs a number")?;
                seed = text.parse().map_err(|_| format!("invalid seed '{text}'"))?;
            }
            "--max-duration" => {
                let text = args.next().ok_or("--max-duration needs a duration")?;
                let duration = Duration::parse_text(&text, true)
                    .ok_or(format!("invalid duration '{text}'"))?;
                max_duration = duration.to_virtual_time();
            }
            "--trace" => trace = Some(PathBuf::from(args.next().ok_or("--trace needs a file")?)),
            "--coverage" => {
                coverage = Some(PathBuf::from(args.next().ok_or("--coverage needs a file")?));
            }
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument '{arg}'")),
        }
    }
    let file = file.ok_or(
        "usage: run_scenario <file.arena> [--seed N] [--max-duration 10s] [--trace out.jsonl] [--coverage c.json]",
    )?;
    Ok(Arguments {
        file,
        seed,
        max_duration,
        trace,
        coverage,
    })
}

fn error(message: &str) -> ExitCode {
    eprintln!("❌ {message}");
    println!(
        "{}",
        serde_json::json!({ "status": "ERROR", "error": message })
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args = match arguments() {
        Ok(args) => args,
        Err(message) => return error(&message),
    };
    let file = std::path::absolute(&args.file).unwrap_or_else(|_| args.file.clone());
    let folder = file.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let scenario = match ImportResolver::new(vec![folder]).resolve_file(&file) {
        Ok(scenario) => scenario,
        Err(load) => return error(&load.to_string()),
    };
    match analyze(&scenario) {
        Ok(warnings) => warnings.iter().for_each(|w| eprintln!("⚠️ {w}")),
        Err(errors) => return error(&errors.to_string()),
    }
    let plan = match compile(&scenario) {
        Ok(plan) => plan,
        Err(compile_error) => return error(&compile_error.to_string()),
    };
    let options = RunOptions {
        seed: args.seed,
        max_duration: args.max_duration,
        ..RunOptions::default()
    };
    let mut oracle = Xoshiro256StarStar::new(args.seed);
    let outcome = match Runner::new(&plan, options).run(&mut oracle) {
        Ok(outcome) => outcome,
        Err(run_error) => return error(&run_error.to_string()),
    };
    println!("{}", outcome.report.to_json_text());
    let written = args
        .trace
        .as_ref()
        .map(|trace| (trace, std::fs::write(trace, json_lines(&outcome.frames))));
    if let Some((trace, Err(write_error))) = written {
        eprintln!(
            "⚠️ Could not write the trace to '{}': {write_error}",
            trace.display()
        );
    }
    if let Some(path) = &args.coverage {
        let text = serde_json::to_string_pretty(&outcome.coverage.to_json()).unwrap_or_default();
        if let Err(write_error) = std::fs::write(path, text) {
            eprintln!(
                "⚠️ Could not write the coverage to '{}': {write_error}",
                path.display()
            );
        }
    }
    if outcome.report.is_success {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
