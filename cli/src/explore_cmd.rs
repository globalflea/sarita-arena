// Copyright (c) 2026 the Sarita project authors

//! `explore <file.arena>` and `replay <counterexample.json>`.

use std::path::{Path, PathBuf};

use sarita_arena::explore::{
    ArenaCounterexample, Exploration, ExploreError, ExploreOptions, SearchSettings, explore,
    replay, weak_check_warning,
};
use sarita_arena::report::{JUnitEntry, Report};
use sarita_arena::trace::json_lines;
use sarita_sim::ExplorationStrategy;

use crate::args::{Parsed, Spec, UsageError};
use crate::batch::default_workers;
use crate::load::{absolute, environment_components, load_checked};
use crate::out::{Console, display, out, write_atomically};
use crate::run_cmd::{DEFAULT_DURATION, write_junit};
use crate::{EXIT_ERROR, EXIT_FAILED};

/// The options of `explore`.
pub const EXPLORE_SPEC: Spec = Spec {
    command: "explore",
    values: &[
        "--env",
        "--out",
        "--junit",
        "--seed",
        "--max-losses",
        "--max-choice-index",
        "--workers",
        "--max-runs",
        "--assume-loss",
        "--max-duration",
    ],
    flags: &["--all", "--ties"],
};

/// The options of `replay`.
pub const REPLAY_SPEC: Spec = Spec {
    command: "replay",
    values: &["--trace"],
    flags: &[],
};

const CONSOLE: Console = Console { json: false };

/// Explores `file`. Exit codes: 0 no failure and the search complete, 1 counterexample(s), 2 error, refusal,
/// incomplete search, or an output file that could not be written.
pub fn run(file: &str, parsed: &Parsed) -> Result<u8, UsageError> {
    let whole = "a whole number";
    let max_losses = parsed.number("--max-losses", 2usize, whole, |_| true)?;
    let max_choice_index = parsed.number("--max-choice-index", 500usize, whole, |_| true)?;
    // The explorer runs schedules one after another; results never depend on the worker count.
    let _workers = parsed.number(
        "--workers",
        default_workers(),
        "a whole number of at least 1",
        |n: usize| n >= 1,
    )?;
    let max_runs = match parsed.value("--max-runs") {
        None => None,
        Some(_) => Some(parsed.number(
            "--max-runs",
            1usize,
            "a whole number of at least 1",
            |n| n >= 1,
        )?),
    };
    let assumed_loss = match parsed.value("--assume-loss") {
        None => None,
        Some(_) => Some(
            parsed.number("--assume-loss", 0.0f64, "a probability", |p: f64| {
                !p.is_nan()
            })?,
        ),
    };
    let options = ExploreOptions {
        seed: parsed.seed("--seed", 42)?,
        max_duration: parsed.duration("--max-duration", DEFAULT_DURATION)?,
        assumed_loss,
        explore_ties: parsed.flag("--ties"),
    };
    let settings = SearchSettings {
        strategy: ExplorationStrategy::DeviationBounded {
            max_deviations: max_losses,
            max_choice_index,
        },
        max_runs,
        all: parsed.flag("--all"),
    };
    let out_path = parsed.value("--out").unwrap_or("counterexample.json");
    if let Some(env) = parsed.value("--env") {
        // Exploration runs in virtual time only: an environment that binds live nodes is refused (Swift's
        // preflight, before the probability check).
        let refusal = match environment_components(&absolute(env)) {
            Err(error) => Some(error),
            Ok(names) if !names.is_empty() => Some(format!(
                "exploration runs in virtual time only; the environment binds live nodes: {}",
                names.join(", ")
            )),
            Ok(_) => None,
        };
        if let Some(refusal) = refusal {
            out(&format!("❌ Exploration error: {refusal}"));
            return Ok(EXIT_ERROR);
        }
    }
    if let Some(p) = assumed_loss
        && !(0.0..=1.0).contains(&p)
    {
        // Refused before the scenario is loaded, as Swift's preflight does.
        out(&format!(
            "❌ Exploration error: {}",
            ExploreError::InvalidProbability(p)
        ));
        return Ok(EXIT_ERROR);
    }
    let path = absolute(file);
    let found = match load_checked(&path).and_then(|scenario| {
        if let Some(warning) = weak_check_warning(&scenario) {
            out(&warning);
        }
        explore(
            &scenario,
            &path.display().to_string(),
            &options,
            &settings,
            &mut |_| false,
        )
        .map_err(|e| e.to_string())
    }) {
        Ok(found) => found,
        Err(error) => {
            out(&format!("❌ Exploration error: {error}"));
            return Ok(EXIT_ERROR);
        }
    };
    for line in &found.lines {
        out(&display(line));
    }
    if let Some(seen) = found.report.max_choice_index_seen
        && seen >= max_choice_index
    {
        crate::out::err(&format!(
            "⚠️ runs made up to {} choices; decisions from choice {max_choice_index} on were not explored \
             (--max-choice-index)",
            seen.saturating_add(1)
        ));
    }
    let mut written = save(&found, settings.all, out_path);
    if let Some(junit) = parsed.value("--junit") {
        written &= explore_junit(&found, file, junit);
    }
    Ok(if written {
        found.exit_code()
    } else {
        EXIT_ERROR
    })
}

/// The counterexample file, or with `--all` one file per counterexample, `<out stem>-<schedule>.<ext>`.
fn save(found: &Exploration, all: bool, out_path: &str) -> bool {
    let write = |path: &Path, cx: &ArenaCounterexample| match write_atomically(path, &cx.encoded())
    {
        Ok(()) => true,
        Err(error) => {
            out(&format!(
                "❌ Could not write the counterexample to '{}': {error}",
                path.display()
            ));
            false
        }
    };
    if !all {
        let Some(cx) = found.counterexample() else {
            return true;
        };
        let ok = write(Path::new(out_path), cx);
        if ok {
            out(&format!(
                "   saved: {out_path} (sarita-arena-runner replay {out_path})"
            ));
        }
        return ok;
    }
    let Some(first) = found.counterexamples.first() else {
        return true;
    };
    let path = PathBuf::from(out_path);
    let extension = path
        .extension()
        .map_or_else(|| "json".to_owned(), |e| e.to_string_lossy().into_owned());
    let stem = path.with_extension("");
    let numbered = |cx: &ArenaCounterexample| {
        PathBuf::from(format!(
            "{}-{}.{extension}",
            stem.display(),
            cx.counterexample.schedule
        ))
    };
    let mut ok = true;
    for cx in &found.counterexamples {
        ok &= write(&numbered(cx), cx);
    }
    if ok {
        let count = found.counterexamples.len();
        let stem_name = stem
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        out(&display(&format!(
            "   saved: {count} file{}, {stem_name}-<schedule>.{extension} (sarita-arena-runner replay {})",
            if count == 1 { "" } else { "s" },
            absolute(&numbered(first).display().to_string()).display()
        )));
    }
    ok
}

fn explore_junit(found: &Exploration, file: &str, path: &str) -> bool {
    let mut report = found
        .failing_run
        .as_ref()
        .map_or_else(|| found.natural.clone(), |run| run.report.clone());
    if found.counterexample().is_none() && !found.report.completed {
        let mut incomplete = Report::aborted(
            report.scenario_name.clone(),
            format!("exploration not complete: {}", found.coverage),
        );
        incomplete.all_barriers_satisfied = true;
        incomplete.total_events_processed = report.total_events_processed;
        incomplete.active_scene = report.active_scene.clone();
        report = incomplete;
    }
    write_junit(&[JUnitEntry::new(file, &report)], path, CONSOLE)
}

/// Replays a counterexample file. Exit codes: 1 the failure reproduced, 2 it did not, or an error.
pub fn replay_command(file: &str, parsed: &Parsed) -> Result<u8, UsageError> {
    let trace = parsed.value("--trace");
    let result = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read '{file}': {e}"))
        .and_then(|text| ArenaCounterexample::decoded(&text).map_err(|e| e.to_string()))
        .and_then(|cx| {
            let scenario = load_checked(Path::new(&cx.scenario_file))?;
            out(&format!(
                "🔁 Replaying {file}: '{}', schedule {}, {} logged choices",
                scenario.name,
                cx.counterexample.schedule,
                cx.counterexample.log.entries.len()
            ));
            let outcome = replay(&cx, &scenario).map_err(|e| e.to_string())?;
            for line in cx.describe() {
                out(&display(&line));
            }
            out(&format!(
                "   reproduced: {} failure(s), first at t={}",
                outcome.report.failures.len(),
                cx.time().clock_string()
            ));
            if let Some(trace) = trace {
                write_atomically(Path::new(trace), &json_lines(&outcome.frames))
                    .map_err(|e| format!("cannot write the trace to '{trace}': {e}"))?;
                out(&format!("   trace: {trace}"));
            }
            Ok(())
        });
    Ok(match result {
        Ok(()) => EXIT_FAILED,
        Err(error) => {
            out(&format!("❌ Replay error: {error}"));
            EXIT_ERROR
        }
    })
}
