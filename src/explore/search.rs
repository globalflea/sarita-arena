// Copyright (c) 2026 the Sarita project authors

//! The exploration itself: refusals, the natural run, the search, the replays, and the text the CLI prints.

use sarita_sim::{
    ExplorationReport, ExplorationStrategy, ExploringOracle, Progress, ScheduleExplorer,
};

use super::all::{describe_all, failure_sets};
use super::text::{arena_coverage, c_exponent, c_general, search_coverage, verb};
use super::witness_failure;
use super::{ArenaCounterexample, ArenaScenario, ExploreError, ExploreOptions, FailureSet};
use crate::lang::Scenario;
use crate::plan::{CompileOptions, Plan, compile_with};
use crate::report::{MessageChoice, Report};
use crate::run::RunOutcome;

/// What a search covers and how it ends.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchSettings {
    /// Which schedules to run (`--max-losses k`, `--max-choice-index n`: deviation-bounded).
    pub strategy: ExplorationStrategy,
    /// `--max-runs`: the most search runs.
    pub max_runs: Option<usize>,
    /// `--all`: keep going after the first counterexample and group every failing schedule.
    pub all: bool,
}

/// What `explore` found, with the lines the CLI prints. Nothing in it depends on timing, except where the caller's
/// stop check cut the search (the report then says it is not complete).
#[derive(Debug, Clone, PartialEq)]
pub struct Exploration {
    /// The natural run (no decision changed); it passed.
    pub natural: Report,
    /// The natural run's choice points.
    pub natural_choices: usize,
    /// The explorer's report.
    pub report: ExplorationReport,
    /// The search's claim and why it stopped, in Swift's words.
    pub coverage: String,
    /// Every counterexample, in schedule order: one at most unless `all`.
    pub counterexamples: Vec<ArenaCounterexample>,
    /// `all`: the minimal sets of changed messages (empty otherwise).
    pub failure_sets: Vec<FailureSet>,
    /// The first counterexample's run, from its replay.
    pub failing_run: Option<RunOutcome>,
    /// What the CLI prints.
    pub lines: Vec<String>,
}

impl Exploration {
    /// The first counterexample (fewest changed decisions, then lowest schedule).
    pub fn counterexample(&self) -> Option<&ArenaCounterexample> {
        self.counterexamples.first()
    }

    /// 0 no failure and the search complete, 1 counterexample, 2 incomplete.
    pub fn exit_code(&self) -> u8 {
        if self.counterexample().is_some() {
            1
        } else if self.report.completed {
            0
        } else {
            2
        }
    }
}

fn compiled(scenario: &Scenario, options: &ExploreOptions) -> Result<Plan, ExploreError> {
    if let Some(p) = options.assumed_loss
        && !(0.0..=1.0).contains(&p)
    {
        return Err(ExploreError::InvalidProbability(p));
    }
    let compile = CompileOptions {
        assumed_loss: options.assumed_loss,
        ..CompileOptions::default()
    };
    let plan = compile_with(scenario, &compile)?;
    match plan.live_only_refusal("exploration and replay") {
        Some(refusal) => Err(ExploreError::LiveOnly(refusal)),
        None => Ok(plan),
    }
}

/// Explores `scenario` (from `file`, an absolute path): refuses an invalid assumed loss and a natural run that
/// already fails, runs the search (asking `should_stop` before every run), and replays the counterexample it found
/// or, with `settings.all`, every counterexample, grouped into minimal sets.
pub fn explore(
    scenario: &Scenario,
    file: &str,
    options: &ExploreOptions,
    settings: &SearchSettings,
    should_stop: &mut dyn FnMut(&Progress) -> bool,
) -> Result<Exploration, ExploreError> {
    let plan = compiled(scenario, options)?;
    let mut arena = ArenaScenario::new(&plan, options);
    let mut oracle = ExploringOracle::natural(options.seed);
    let natural = arena.run_once(&mut oracle)?.report;
    if !natural.failures.is_empty() {
        return Err(ExploreError::NaturalRunFails(natural.failures));
    }
    let natural_choices = oracle.choices().len();
    let explorer = ScheduleExplorer {
        strategy: settings.strategy.clone(),
        seed: options.seed,
        max_runs: settings.max_runs,
        stop_at_first: !settings.all,
        minimise: true,
        deviation_kinds: None,
    };
    let report = explorer.explore_until(&mut arena, should_stop)?;
    let coverage = search_coverage(&settings.strategy, &report.stop, report.runs);
    let mut lines = vec![
        header(&scenario.name, options),
        format!("   natural run: passes, {natural_choices} message choice points"),
    ];
    let mut found = Exploration {
        natural,
        natural_choices,
        report,
        coverage,
        counterexamples: Vec::new(),
        failure_sets: Vec::new(),
        failing_run: None,
        lines: Vec::new(),
    };
    let Some(first) = found.report.counterexamples.first().cloned() else {
        let runs = found.report.runs;
        lines.push(if found.report.completed {
            let claim = arena_coverage(&settings.strategy, options.explore_ties);
            format!("✅ {claim}: no failure ({runs} runs)")
        } else {
            format!(
                "⚠️ {}: not found within budget ({runs} runs)",
                found.coverage
            )
        });
        found.lines = lines;
        return Ok(found);
    };
    if settings.all {
        let all = failure_sets(&found.report, &mut arena, (file, &scenario.name), options)?;
        lines.extend(describe_all(
            &all.sets,
            &found.report,
            &found.coverage,
            all.files.len(),
        ));
        found.counterexamples = all.files;
        found.failure_sets = all.sets;
        found.failing_run = all.first;
        found.lines = lines;
        return Ok(found);
    }
    let replayed = ScheduleExplorer::replay(&first, &mut arena)?.output;
    let changed: Vec<MessageChoice> = first
        .deviations
        .iter()
        .filter_map(|d| {
            replayed
                .report
                .message_choices
                .iter()
                .find(|c| c.index == d.index)
                .cloned()
        })
        .collect();
    let deviations = first.deviations.len();
    let cx = ArenaCounterexample {
        scenario_file: file.to_owned(),
        scenario_name: scenario.name.clone(),
        options: *options,
        changed_messages: changed,
        witness_index: witness_failure(&replayed.report).map_or(0, |(i, _)| i),
        counterexample: first,
    };
    lines.push(format!(
        "❌ counterexample after {} runs (schedule {}), {deviations} changed decision{}:",
        found.report.runs,
        cx.counterexample.schedule,
        if deviations == 1 { "" } else { "s" }
    ));
    lines.extend(cx.describe());
    found.counterexamples = vec![cx];
    found.failing_run = Some(replayed);
    found.lines = lines;
    Ok(found)
}

/// Replays a counterexample file against `scenario` and checks the run fails the same check (name and position
/// among the run's failures) at the same time and uses the whole choice log.
pub fn replay(file: &ArenaCounterexample, scenario: &Scenario) -> Result<RunOutcome, ExploreError> {
    let plan = compiled(scenario, &file.options)?;
    let mut arena = ArenaScenario::new(&plan, &file.options);
    let outcome = ScheduleExplorer::replay(&file.counterexample, &mut arena)?.output;
    let actual = witness_failure(&outcome.report).map_or(0, |(i, _)| i);
    if actual != file.witness_index {
        return Err(ExploreError::WitnessMismatch {
            expected: file.witness_index,
            actual,
        });
    }
    Ok(outcome)
}

impl ArenaCounterexample {
    /// The changed messages, the failing check and the likelihood, one per line.
    pub fn describe(&self) -> Vec<String> {
        let cx = &self.counterexample;
        let mut lines: Vec<String> = cx
            .deviations
            .iter()
            .map(|d| {
                let message = self
                    .changed_messages
                    .iter()
                    .find(|m| m.index == d.index)
                    .map_or_else(
                        || format!("{} (choice {})", d.point.site, d.index),
                        MessageChoice::summary,
                    );
                format!("   - {}: {message}", verb(d))
            })
            .collect();
        lines.push(format!(
            "   fails at t={}: {}",
            self.time().clock_string(),
            self.explanation()
        ));
        if let Some(likelihood) = self.likelihood() {
            let assumption = self.options.assumed_loss.map_or(String::new(), |p| {
                format!(", assuming loss {} on links without `loss`", c_general(p))
            });
            lines.push(format!(
                "   likelihood: {} per run{assumption}",
                c_exponent(likelihood, 1)
            ));
        }
        lines
    }
}

fn header(name: &str, options: &ExploreOptions) -> String {
    let loss = options.assumed_loss.map_or(String::new(), |p| {
        format!(", assumed loss {} on links without `loss`", c_general(p))
    });
    let ties = if options.explore_ties {
        ", ties explored"
    } else {
        ""
    };
    format!(
        "🔎 Exploring '{name}': seed {}, runs of {}{loss}{ties}",
        options.seed,
        options.max_duration.clock_string()
    )
}
