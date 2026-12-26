// Copyright (c) 2026 the Sarita project authors

//! Many independent runs at once (folder runs and sweeps), virtual time only: each run loads and compiles its own
//! plan, workers take the next job from a shared counter, and results come back in input order whatever the
//! order in which they finish.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use sarita_arena::VirtualTime;
use sarita_arena::report::{Coverage, Report};
use sarita_arena::run::{RunOptions, Runner};
use sarita_arena::trace::Frame;
use sarita_sim::Xoshiro256StarStar;

use crate::args::{UsageError, invalid};
use crate::load::{compiled, file_name, load_checked};

/// Seeds a sweep may run at most (`--seeds a..b` with `b − a` below this).
pub const MAX_SEEDS: u64 = 1_000_000;

/// One run's outcome: everything the reports need.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// The scenario file (absolute path).
    pub file: String,
    /// The run's seed.
    pub seed: u64,
    /// The report (a failed one with the error as its reason when the file did not load).
    pub report: Report,
    /// The mocks' coverage.
    pub coverage: Coverage,
    /// The trace of a failed run, when artifacts are kept.
    pub trace: Option<Vec<Frame>>,
}

/// `min(8, cores)`, as Swift.
pub fn default_workers() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
}

/// `--seeds 1..200` or `--seeds 3,7,12`.
pub fn seeds(text: &str) -> Result<Vec<u64>, UsageError> {
    let expected =
        "a range such as 1..200 (low ≤ high, at most 1000000 seeds) or a list such as 3,7,12";
    if let Some((low, high)) = text.split_once("..") {
        let (Ok(low), Ok(high)) = (low.trim().parse::<u64>(), high.trim().parse::<u64>()) else {
            return Err(invalid("--seeds", text, expected));
        };
        if low > high || high - low >= MAX_SEEDS {
            return Err(invalid("--seeds", text, expected));
        }
        return Ok((low..=high).collect());
    }
    let list: Option<Vec<u64>> = text.split(',').map(|s| s.trim().parse().ok()).collect();
    match list {
        Some(list) if !list.is_empty() => Ok(list),
        _ => Err(invalid("--seeds", text, expected)),
    }
}

/// Loads, compiles and runs `file` with `seed`; a load error becomes a failed report.
pub fn run_one(file: &Path, seed: u64, max_duration: VirtualTime, keep_trace: bool) -> Outcome {
    let name = file.display().to_string();
    let failed = |reason: String| Outcome {
        file: name.clone(),
        seed,
        report: Report::aborted(file_name(file), reason),
        coverage: Coverage::default(),
        trace: None,
    };
    let plan = match load_checked(file).and_then(|scenario| compiled(&scenario)) {
        Ok(plan) => plan,
        Err(reason) => return failed(reason),
    };
    if let Some(refusal) = plan.live_only_refusal("a virtual run") {
        return failed(refusal);
    }
    let options = RunOptions {
        seed,
        max_duration,
        ..RunOptions::default()
    };
    match Runner::new(&plan, options).run(&mut Xoshiro256StarStar::new(seed)) {
        Ok(outcome) => {
            let trace = (keep_trace && !outcome.report.is_success).then_some(outcome.frames);
            Outcome {
                file: name,
                seed,
                report: outcome.report,
                coverage: outcome.coverage,
                trace,
            }
        }
        Err(error) => failed(error.to_string()),
    }
}

/// Runs every job on up to `workers` threads; the outcomes are in the order of `jobs`.
pub fn run_all(
    jobs: &[(PathBuf, u64)],
    workers: usize,
    max_duration: VirtualTime,
    keep_trace: bool,
) -> Vec<Outcome> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some((file, seed)) = jobs.get(index) else {
                break;
            };
            done.push((index, run_one(file, *seed, max_duration, keep_trace)));
        }
        done
    };
    let threads = workers.clamp(1, jobs.len().max(1));
    let mut results: Vec<Option<Outcome>> = vec![None; jobs.len()];
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, work).ok())
            .collect();
        let mut finished: Vec<(usize, Outcome)> = Vec::new();
        if handles.is_empty() {
            finished = work();
        }
        for handle in handles {
            if let Ok(done) = handle.join() {
                finished.extend(done);
            }
        }
        for (index, outcome) in finished {
            if let Some(slot) = results.get_mut(index) {
                *slot = Some(outcome);
            }
        }
    });
    results
        .into_iter()
        .zip(jobs)
        .map(|(outcome, (file, seed))| {
            outcome.unwrap_or_else(|| Outcome {
                file: file.display().to_string(),
                seed: *seed,
                report: Report::aborted(file_name(file), "the run did not finish (internal error)"),
                coverage: Coverage::default(),
                trace: None,
            })
        })
        .collect()
}
