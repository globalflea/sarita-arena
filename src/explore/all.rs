// Copyright (c) 2026 the Sarita project authors

//! `explore --all`: every counterexample, replayed, grouped into minimal sets of changed messages.

use std::collections::BTreeSet;

use sarita_sim::{ExplorationReport, ScheduleExplorer};

use super::text::{c_exponent, verb};
use super::{ArenaCounterexample, ArenaScenario, ExploreError, ExploreOptions, witness_failure};
use crate::report::{MessageChoice, MessageChoiceCause};
use crate::run::RunOutcome;

/// A minimal set of changed messages that makes a scenario fail, with every failing schedule that contains it.
#[derive(Debug, Clone, PartialEq)]
pub struct FailureSet {
    /// The set's changed messages, from its lowest-numbered (minimised) counterexample's run.
    pub messages: Vec<MessageChoice>,
    /// That counterexample: the first failing check, its time and the likelihood.
    pub counterexample: ArenaCounterexample,
    /// Every failing schedule grouped here, ascending: the set's own, and those whose changed messages contain it.
    pub schedules: Vec<usize>,
}

/// One changed message, identified across runs: the n-th message of its type on its link (or chaos site, or the
/// n-th reordering of that work), and whether it was lost. Choice indexes cannot identify it, since an earlier loss
/// (and the re-sends it causes) shifts every later index.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct MessageKey {
    cause: MessageChoiceCause,
    source: String,
    target: String,
    event_type: String,
    occurrence: usize,
    dropped: bool,
}

/// What `failure_sets` hands back: every counterexample as a file, the first one's run, and the sets.
pub(super) struct AllFound {
    pub(super) files: Vec<ArenaCounterexample>,
    pub(super) first: Option<RunOutcome>,
    pub(super) sets: Vec<FailureSet>,
}

/// Every counterexample of `report` (already minimised by the explorer), replayed once, and the minimal sets they
/// form. Counterexamples are taken by number of changed messages, then schedule number: one whose changed messages
/// contain an earlier set's is grouped into that set rather than reported again.
pub(super) fn failure_sets(
    report: &ExplorationReport,
    scenario: &mut ArenaScenario<'_>,
    (file, name): (&str, &str),
    options: &ExploreOptions,
) -> Result<AllFound, ExploreError> {
    let mut files = Vec::new();
    let mut keyed: Vec<(BTreeSet<MessageKey>, usize)> = Vec::new();
    let mut first = None;
    for cx in &report.counterexamples {
        let run = ScheduleExplorer::replay(cx, scenario)?.output;
        let choices = &run.report.message_choices;
        let changed: Vec<MessageChoice> = cx
            .deviations
            .iter()
            .filter_map(|d| choices.iter().find(|c| c.index == d.index).cloned())
            .collect();
        let keys = changed.iter().map(|c| key(c, choices)).collect();
        let witness_index = witness_failure(&run.report).map_or(0, |(i, _)| i);
        keyed.push((keys, files.len()));
        files.push(ArenaCounterexample {
            scenario_file: file.to_owned(),
            scenario_name: name.to_owned(),
            options: *options,
            changed_messages: changed,
            counterexample: cx.clone(),
            witness_index,
        });
        if first.is_none() {
            first = Some(run);
        }
    }
    keyed.sort_by_key(|(keys, i)| {
        (
            keys.len(),
            files.get(*i).map_or(0, |f| f.counterexample.schedule),
        )
    });
    let mut sets: Vec<(BTreeSet<MessageKey>, usize, Vec<usize>)> = Vec::new();
    for (keys, i) in keyed {
        let Some(entry) = files.get(i) else { continue };
        let schedule = entry.counterexample.schedule;
        match sets.iter_mut().find(|(set, _, _)| set.is_subset(&keys)) {
            Some((_, _, schedules)) => schedules.push(schedule),
            None => sets.push((keys, i, vec![schedule])),
        }
    }
    let sets = sets
        .into_iter()
        .filter_map(|(_, i, mut schedules)| {
            schedules.sort_unstable();
            files.get(i).map(|file| FailureSet {
                messages: file.changed_messages.clone(),
                counterexample: file.clone(),
                schedules,
            })
        })
        .collect();
    Ok(AllFound { files, first, sets })
}

fn key(choice: &MessageChoice, choices: &[MessageChoice]) -> MessageKey {
    let occurrence = choices
        .iter()
        .take_while(|c| c.index < choice.index)
        .filter(|c| {
            c.cause == choice.cause
                && c.source == choice.source
                && c.target == choice.target
                && c.event_type == choice.event_type
        })
        .count();
    MessageKey {
        cause: choice.cause,
        source: choice.source.clone(),
        target: choice.target.clone(),
        event_type: choice.event_type.clone(),
        occurrence,
        dropped: choice.dropped,
    }
}

/// The `--all` report: one block per minimal set (its messages, first failing check and likelihood), then a line
/// when a budget cut the search.
pub(super) fn describe_all(
    sets: &[FailureSet],
    report: &ExplorationReport,
    coverage: &str,
    schedules: usize,
) -> Vec<String> {
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    let mut lines = vec![format!(
        "❌ {schedules} failing schedule{} after {} runs, {} minimal set{} of changed messages:",
        plural(schedules),
        report.runs,
        sets.len(),
        plural(sets.len())
    )];
    for (n, set) in sets.iter().enumerate() {
        let file = &set.counterexample;
        let count = set.messages.len();
        let numbers: Vec<String> = set.schedules.iter().map(ToString::to_string).collect();
        lines.push(format!(
            "   set {}: {count} message{}, schedule{} {}",
            n.saturating_add(1),
            plural(count),
            plural(set.schedules.len()),
            numbers.join(", ")
        ));
        for d in &file.counterexample.deviations {
            let message = set
                .messages
                .iter()
                .find(|m| m.index == d.index)
                .map_or_else(
                    || format!("{} (choice {})", d.point.site, d.index),
                    MessageChoice::compact,
                );
            lines.push(format!("     - {}: {message}", verb(d)));
        }
        lines.push(format!(
            "     fails at t={}: {}",
            file.time().clock_string(),
            file.explanation()
        ));
        if let Some(likelihood) = file.likelihood() {
            lines.push(format!(
                "     likelihood: {} per run",
                c_exponent(likelihood, 1)
            ));
        }
    }
    if !report.completed {
        lines.push(format!(
            "⚠️ not complete: {coverage}; the list covers only the schedules run"
        ));
    }
    lines
}
