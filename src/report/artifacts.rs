// Copyright (c) 2026 the Sarita project authors

//! The artifacts of a failed run in a folder run or a sweep (`--artifacts DIR`): a folder `<scenario>-seed<N>`
//! with `report.txt` (the failures, one line each, and the rerun command), `trace.jsonl` and `coverage.json`, laid
//! out as the Swift runner writes them. The files are returned as text; writing them is the caller's.

use std::path::Path;

use super::{Coverage, Report};
use crate::trace::{Frame, json_lines};

/// One failed run's artifact folder: its name (inside the artifacts directory) and its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactFolder {
    /// `<scenario file stem>-seed<N>`.
    pub name: String,
    /// File name and contents, in the order Swift writes them.
    pub files: Vec<(&'static str, String)>,
}

impl ArtifactFolder {
    /// The artifacts of the run of `file` with `seed`. `trace` is the run's frames when kept (a run that could not
    /// be loaded has none).
    ///
    /// `report.txt` lists each failure in compiler style (after the scenario's documentation, and each with its
    /// check's, when there are documentation comments); the report's one-line reason is added only when there is
    /// no failure (a scenario that did not load). Swift adds it always, so the first failure appeared twice.
    pub fn of_failed_run(
        file: &str,
        seed: u64,
        report: &Report,
        trace: Option<&[Frame]>,
        coverage: &Coverage,
    ) -> ArtifactFolder {
        let stem = Path::new(file)
            .file_stem()
            .map_or_else(|| file.to_owned(), |s| s.to_string_lossy().into_owned());
        let mut lines = Vec::new();
        if let Some(text) = report.documentation() {
            lines.extend([text.to_owned(), String::new()]);
        }
        lines.extend(report.failures.iter().map(|f| f.documented_style()));
        if report.failures.is_empty() {
            lines.extend(report.failure_reason.iter().cloned());
        }
        lines.push(String::new());
        lines.push(format!(
            "rerun: sarita-arena-runner run {file} --seed {seed}"
        ));
        let mut files = vec![("report.txt", lines.join("\n"))];
        if let Some(frames) = trace {
            files.push(("trace.jsonl", json_lines(frames)));
        }
        files.push(("coverage.json", coverage.to_json_text()));
        ArtifactFolder {
            name: format!("{stem}-seed{seed}"),
            files,
        }
    }
}
