// Copyright (c) 2026 the Sarita project authors

//! Mistakes in a description: each with its file, line and column, what is wrong, and what was expected there when
//! that can be said.

use std::fmt;

use thiserror::Error;

use crate::files::Sources;
use crate::limits;

/// The most characters of a source line kept for the caret display.
const EXCERPT: usize = 160;

/// A place in one of a description's files (line and column from 1; the column counts characters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Place {
    /// The index of the file in [`Protocol::files`](crate::Protocol::files).
    pub file: usize,
    /// The line, from 1.
    pub line: usize,
    /// The column, from 1, in characters.
    pub column: usize,
}

/// One mistake in a description.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{file}:{line}:{column}: {message}{}", expected_text(.expected))]
pub struct WireError {
    /// The file, as it was given or as the import resolved.
    pub file: String,
    /// The line, from 1.
    pub line: usize,
    /// The column, from 1, in characters.
    pub column: usize,
    /// What is wrong.
    pub message: String,
    /// What would have been right there, when that can be said.
    pub expected: Option<String>,
    /// The source line (a part of it when it is very long).
    excerpt: String,
    /// How many characters of `excerpt` come before the mistake.
    before: usize,
}

fn expected_text(expected: &Option<String>) -> String {
    expected
        .as_ref()
        .map(|e| format!(" (expected {e})"))
        .unwrap_or_default()
}

impl WireError {
    /// The source line with the mistake and a caret under it (two lines, no newline at the end). Tabs keep their
    /// place so the caret lines up. A very long line is cut to the part around the mistake.
    pub fn caret(&self) -> String {
        let pad: String = self
            .excerpt
            .chars()
            .take(self.before)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        format!("{}\n{pad}^", self.excerpt)
    }
}

/// Why a description could not be used.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Failure {
    /// The file itself could not be read.
    #[error("cannot read '{file}': {reason}")]
    Unreadable {
        /// The file.
        file: String,
        /// Why.
        reason: String,
    },
    /// The description has mistakes, in the order of the files and lines.
    #[error("{}", listed(.errors, *.omitted))]
    Invalid {
        /// The mistakes, at most [`limits::ERRORS`].
        errors: Vec<WireError>,
        /// How many more there are.
        omitted: usize,
    },
}

fn listed(errors: &[WireError], omitted: usize) -> String {
    let mut lines: Vec<String> = errors.iter().map(WireError::to_string).collect();
    if omitted > 0 {
        lines.push(format!("and {omitted} more"));
    }
    lines.join("\n")
}

impl Failure {
    /// The mistakes (none when the file could not be read).
    pub fn errors(&self) -> &[WireError] {
        match self {
            Failure::Unreadable { .. } => &[],
            Failure::Invalid { errors, .. } => errors,
        }
    }

    /// What `wire check` prints of the description in `file`: every mistake with its line and a caret under the place,
    /// then how many there are.
    pub fn report(&self, file: &str) -> String {
        let (errors, omitted) = match self {
            Failure::Unreadable { file, reason } => {
                return format!("❌ Cannot read '{file}': {reason}");
            }
            Failure::Invalid { errors, omitted } => (errors, *omitted),
        };
        let mut lines = Vec::new();
        for error in errors {
            lines.push(format!("❌ {error}"));
            lines.extend(error.caret().lines().map(|line| format!("   {line}")));
        }
        let count = errors.len().saturating_add(omitted);
        let mistakes = if count == 1 { "mistake" } else { "mistakes" };
        let shown = if omitted > 0 {
            format!(" (the first {} shown)", errors.len())
        } else {
            String::new()
        };
        lines.push(format!("{count} {mistakes} in '{file}'{shown}"));
        lines.join("\n")
    }
}

/// A mistake while it is collected.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Issue {
    place: Place,
    message: String,
    expected: Option<String>,
}

/// The mistakes found so far. Only so many are kept; all are counted.
#[derive(Debug, Default)]
pub(crate) struct Issues {
    kept: Vec<Issue>,
    count: usize,
}

impl Issues {
    pub(crate) fn add(&mut self, place: Place, message: impl fmt::Display) {
        self.push(place, message.to_string(), None);
    }

    pub(crate) fn add_expecting(
        &mut self,
        place: Place,
        message: impl fmt::Display,
        expected: impl fmt::Display,
    ) {
        self.push(place, message.to_string(), Some(expected.to_string()));
    }

    fn push(&mut self, place: Place, message: String, expected: Option<String>) {
        self.count = self.count.saturating_add(1);
        if self.kept.len() < limits::ERRORS.saturating_mul(10) {
            self.kept.push(Issue {
                place,
                message,
                expected,
            });
        }
    }

    /// How many were found: compare two counts to see whether a step found any.
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The mistakes in the order of the files, each with its source line.
    pub(crate) fn into_failure(mut self, sources: &Sources) -> Failure {
        self.kept.sort();
        let kept = self.kept.len();
        self.kept.dedup();
        let repeated = kept.saturating_sub(self.kept.len());
        let distinct = self.count.saturating_sub(repeated);
        self.kept.truncate(limits::ERRORS);
        let errors: Vec<WireError> = self.kept.into_iter().map(|i| located(i, sources)).collect();
        Failure::Invalid {
            omitted: distinct.saturating_sub(errors.len()),
            errors,
        }
    }
}

fn located(issue: Issue, sources: &Sources) -> WireError {
    let Place { file, line, column } = issue.place;
    let text = sources
        .text(file)
        .split('\n')
        .nth(line.saturating_sub(1))
        .unwrap_or_default()
        .trim_end_matches('\r');
    let before = column.saturating_sub(1);
    let from = if text.chars().nth(EXCERPT).is_some() {
        before.saturating_sub(EXCERPT / 2)
    } else {
        0
    };
    WireError {
        file: sources.name(file).to_owned(),
        line,
        column,
        message: issue.message,
        expected: issue.expected,
        excerpt: text.chars().skip(from).take(EXCERPT).collect(),
        before: before.saturating_sub(from),
    }
}
