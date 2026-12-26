// Copyright (c) 2026 the Sarita project authors

//! The end of a folder run or a sweep: summed coverage, the JUnit file and the artifacts of failed runs.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use sarita_arena::report::{ArtifactFolder, Coverage, JUnitEntry, Report, junit_xml};

use crate::batch::Outcome;
use crate::out::{out, write_atomically};

/// Where a batch writes its files.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    /// `--junit`: one test case per run.
    pub junit: Option<String>,
    /// `--artifacts`: a folder per failed run.
    pub artifacts: Option<String>,
    /// `--coverage`: coverage summed over all runs.
    pub coverage: Option<String>,
}

/// `kind: message` of the first failure, or the reason a run did not load.
pub fn first_failure(report: &Report) -> String {
    report.failures.first().map_or_else(
        || {
            report
                .failure_reason
                .clone()
                .unwrap_or_else(|| "failed".to_owned())
        },
        |f| format!("{}: {}", f.kind, f.message),
    )
}

/// `file` relative to `base` when it is under it.
pub fn relative(file: &str, base: &Path) -> String {
    let prefix = format!("{}/", base.display());
    file.strip_prefix(&prefix).unwrap_or(file).to_owned()
}

/// Prints the summed coverage, writes the coverage, JUnit and artifact files. Returns `false` when a file could
/// not be written (each is reported).
pub fn finish(
    outcomes: &[Outcome],
    settings: &Settings,
    suite_name: &str,
    label: impl Fn(&Outcome) -> String,
) -> bool {
    let mut written = true;
    let mut coverage = Coverage::default();
    for outcome in outcomes {
        coverage.merge(&outcome.coverage);
    }
    if let Some(block) = coverage.console_block("Coverage (all runs)") {
        out(block.trim_end_matches('\n'));
    }
    if let Some(path) = &settings.coverage
        && let Err(error) = write_atomically(Path::new(path), &coverage.to_json_text())
    {
        out(&format!("⚠️ Could not write coverage to '{path}': {error}"));
        written = false;
    }
    if let Some(path) = &settings.junit {
        let entries: Vec<JUnitEntry<'_>> = outcomes
            .iter()
            .map(|o| JUnitEntry::new(label(o), &o.report))
            .collect();
        if let Err(error) =
            write_atomically(Path::new(path), &junit_xml(&entries, suite_name, false))
        {
            out(&format!(
                "⚠️ Could not write JUnit report to '{path}': {error}"
            ));
            written = false;
        }
    }
    if let Some(directory) = &settings.artifacts {
        written &= write_artifacts(outcomes, Path::new(directory));
    }
    written
}

/// Per failed run: `<scenario>-seed<N>/report.txt`, `trace.jsonl`, `coverage.json`. Two failed runs of files with
/// the same name (in different folders) get `-2`, `-3`, … rather than overwriting each other (Swift overwrites).
fn write_artifacts(outcomes: &[Outcome], directory: &Path) -> bool {
    let mut written = true;
    let mut used = BTreeSet::new();
    let failures: Vec<&Outcome> = outcomes.iter().filter(|o| !o.report.is_success).collect();
    for outcome in &failures {
        let artifacts = ArtifactFolder::of_failed_run(
            &outcome.file,
            outcome.seed,
            &outcome.report,
            outcome.trace.as_deref(),
            &outcome.coverage,
        );
        let mut name = artifacts.name.clone();
        let mut n = 1u32;
        while !used.insert(name.clone()) {
            n = n.saturating_add(1);
            name = format!("{}-{n}", artifacts.name);
        }
        let folder = directory.join(&name);
        let result = fs::create_dir_all(&folder).and_then(|()| {
            artifacts
                .files
                .iter()
                .try_for_each(|(file, text)| write_atomically(&folder.join(file), text))
        });
        if let Err(error) = result {
            out(&format!(
                "⚠️ Could not write artifacts to {}: {error}",
                folder.display()
            ));
            written = false;
        }
    }
    if !failures.is_empty() {
        let plural = if failures.len() == 1 { "" } else { "s" };
        out(&format!(
            "🗂️ Artifacts of {} failure{plural} in {}",
            failures.len(),
            directory.display()
        ));
    }
    written
}
