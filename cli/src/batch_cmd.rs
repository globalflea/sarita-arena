// Copyright (c) 2026 the Sarita project authors

//! `sweep <file.arena> --seeds …` and `run <folder>`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use regex::RegexBuilder;
use sarita_arena::VirtualTime;

use crate::args::{Parsed, Spec, UsageError, invalid};
use crate::batch::{Outcome, default_workers, run_all, seeds};
use crate::batch_out::{Settings, finish, first_failure, relative};
use crate::files::scenario_files;
use crate::load::{absolute, file_name};
use crate::out::out;
use crate::run_cmd::DEFAULT_DURATION;
use crate::{EXIT_ERROR, EXIT_FAILED, EXIT_PASSED};

/// The options of `sweep`.
pub const SWEEP_SPEC: Spec = Spec {
    command: "sweep",
    values: &[
        "--seeds",
        "--workers",
        "--max-duration",
        "--junit",
        "--artifacts",
        "--coverage",
    ],
    flags: &[],
};

/// The options of `run <folder>`.
pub const FOLDER_SPEC: Spec = Spec {
    command: "run <folder>",
    values: &[
        "--filter",
        "--seed",
        "--workers",
        "--max-duration",
        "--junit",
        "--artifacts",
        "--coverage",
    ],
    flags: &[],
};

fn settings(parsed: &Parsed) -> Result<(Settings, usize, VirtualTime), UsageError> {
    let workers = parsed.number(
        "--workers",
        default_workers(),
        "a whole number of at least 1",
        |n: usize| n >= 1,
    )?;
    let duration = parsed.duration("--max-duration", DEFAULT_DURATION)?;
    let settings = Settings {
        junit: parsed.value("--junit").map(str::to_owned),
        artifacts: parsed.value("--artifacts").map(str::to_owned),
        coverage: parsed.value("--coverage").map(str::to_owned),
    };
    Ok((settings, workers, duration))
}

/// Runs one scenario once per seed. Exit codes: 0 all passed, 1 any failed, 2 bad options or an output file that
/// could not be written.
pub fn sweep(file: &str, parsed: &Parsed) -> Result<u8, UsageError> {
    let Some(text) = parsed.value("--seeds") else {
        return Err(UsageError::Arguments(
            "'sweep' needs --seeds (a range such as 1..200 or a list such as 3,7,12)".to_owned(),
        ));
    };
    let seeds = seeds(text)?;
    let (settings, workers, duration) = settings(parsed)?;
    let path = absolute(file);
    if !path.is_file() {
        // Swift runs every seed and reports each as failed (exit 1).
        out(&format!("❌ Error: Scenario file not found at '{file}'"));
        return Ok(EXIT_ERROR);
    }
    let refusal = crate::load::load_checked(&path)
        .and_then(|scenario| crate::load::compiled(&scenario))
        .map(|plan| plan.live_only_refusal("sweep"));
    if let Ok(Some(refusal)) = refusal {
        out(&format!("❌ {refusal}"));
        return Ok(EXIT_ERROR);
    }
    let name = file_name(&path);
    out(&format!(
        "🏟️ Sweep {name}: {} seeds, {workers} workers",
        seeds.len()
    ));
    let jobs: Vec<(PathBuf, u64)> = seeds.iter().map(|seed| (path.clone(), *seed)).collect();
    let outcomes = run_all(&jobs, workers, duration, settings.artifacts.is_some());
    let failed: Vec<&Outcome> = outcomes.iter().filter(|o| !o.report.is_success).collect();
    let passed = outcomes.len().saturating_sub(failed.len());
    let rate = passed as f64 / outcomes.len().max(1) as f64 * 100.0;
    out(&format!(
        "📊 {passed}/{} seeds passed ({rate:.1} %)",
        outcomes.len()
    ));
    // Failing seeds grouped by their first failure, largest group first (then the group with the lowest seed:
    // Swift leaves equal-sized groups in hash order).
    let mut groups: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for outcome in &failed {
        groups
            .entry(first_failure(&outcome.report))
            .or_default()
            .push(outcome.seed);
    }
    let mut groups: Vec<(String, Vec<u64>)> = groups.into_iter().collect();
    groups.sort_by_key(|(_, seeds)| (std::cmp::Reverse(seeds.len()), seeds.first().copied()));
    for (cause, seeds) in &groups {
        let shown: Vec<String> = seeds.iter().take(20).map(ToString::to_string).collect();
        let more = if seeds.len() > 20 { ", …" } else { "" };
        out(&format!(
            "❌ {} seed{}: {cause}",
            seeds.len(),
            if seeds.len() == 1 { "" } else { "s" }
        ));
        out(&format!("   seeds {}{more}", shown.join(", ")));
        if let Some(first) = seeds.first() {
            out(&format!(
                "   rerun: sarita-arena-runner run {file} --seed {first}"
            ));
        }
    }
    let written = finish(&outcomes, &settings, &format!("sweep {name}"), |o| {
        format!("seed {}", o.seed)
    });
    Ok(exit_code(failed.is_empty(), written))
}

/// Runs every scenario under `folder`. Exit codes: 0 all passed, 1 any failed, 2 nothing to run, bad options, or
/// an output file that could not be written.
pub fn folder(folder: &str, parsed: &Parsed) -> Result<u8, UsageError> {
    let seed = parsed.seed("--seed", 42)?;
    let (settings, workers, duration) = settings(parsed)?;
    let filter = match parsed.value("--filter") {
        None => None,
        Some(text) => Some(
            RegexBuilder::new(text)
                .case_insensitive(true)
                .size_limit(1 << 20)
                .build()
                .map_err(|_| invalid("--filter", text, "a regular expression"))?,
        ),
    };
    let base = absolute(folder);
    let mut files = match scenario_files(&base) {
        Ok(files) if !files.is_empty() => files,
        Ok(_) => {
            out("❌ no scenario file matches '**/*.arena'");
            return Ok(EXIT_ERROR);
        }
        Err(error) => {
            out(&format!("❌ {error}"));
            return Ok(EXIT_ERROR);
        }
    };
    if let Some(filter) = &filter {
        files.retain(|f| filter.is_match(&f.to_string_lossy()));
    }
    if files.is_empty() {
        let matching = parsed
            .value("--filter")
            .map_or(String::new(), |f| format!(" matches '{f}'"));
        out(&format!("❌ no scenario in {folder}{matching}"));
        return Ok(EXIT_ERROR);
    }
    out(&format!(
        "🏟️ {} scenarios in {folder}, seed {seed}, {workers} workers",
        files.len()
    ));
    let jobs: Vec<(PathBuf, u64)> = files.into_iter().map(|f| (f, seed)).collect();
    let outcomes = run_all(&jobs, workers, duration, settings.artifacts.is_some());
    for outcome in &outcomes {
        let name = relative(&outcome.file, &base);
        if outcome.report.is_success {
            out(&format!("✅ {name}"));
        } else {
            out(&format!("❌ {name}: {}", first_failure(&outcome.report)));
            out(&format!(
                "   rerun: sarita-arena-runner run {} --seed {}",
                outcome.file, outcome.seed
            ));
        }
    }
    let failed = outcomes.iter().filter(|o| !o.report.is_success).count();
    out(&format!(
        "📊 {}/{} scenarios passed",
        outcomes.len().saturating_sub(failed),
        outcomes.len()
    ));
    let suite = format!("run {}", file_name(&base));
    let written = finish(&outcomes, &settings, &suite, |o| relative(&o.file, &base));
    Ok(exit_code(failed == 0, written))
}

fn exit_code(all_passed: bool, written: bool) -> u8 {
    if !written {
        EXIT_ERROR
    } else if all_passed {
        EXIT_PASSED
    } else {
        EXIT_FAILED
    }
}
