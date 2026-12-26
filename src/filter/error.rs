// Copyright (c) 2026 the Sarita project authors

//! A mistake in a filter expression, with its position: byte offset, line and column (both from 1; the column
//! counts characters), and what was expected there when that can be said.

use thiserror::Error;

/// A parse or pattern error in a filter expression.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("line {line}, column {column}: {message}{}", expected_text(.expected))]
pub struct FilterError {
    /// What is wrong.
    pub message: String,
    /// The byte offset of the mistake in the expression.
    pub offset: usize,
    /// The line of the mistake, from 1.
    pub line: usize,
    /// The column of the mistake, from 1, in characters.
    pub column: usize,
    /// What would have been right there, when that can be said.
    pub expected: Option<String>,
}

fn expected_text(expected: &Option<String>) -> String {
    expected
        .as_ref()
        .map(|e| format!(" (expected {e})"))
        .unwrap_or_default()
}

impl FilterError {
    /// An error at byte `offset` of `source` (an offset past the end, or inside a character, is moved back to a
    /// character boundary).
    pub fn at(source: &str, offset: usize, message: impl Into<String>) -> FilterError {
        let mut offset = offset.min(source.len());
        while offset > 0 && !source.is_char_boundary(offset) {
            offset = offset.saturating_sub(1);
        }
        let before = source.get(..offset).unwrap_or_default();
        let line = before.matches('\n').count().saturating_add(1);
        let line_start = before.rfind('\n').map_or(0, |i| i.saturating_add(1));
        let column = before
            .get(line_start..)
            .unwrap_or_default()
            .chars()
            .count()
            .saturating_add(1);
        FilterError {
            message: message.into(),
            offset,
            line,
            column,
            expected: None,
        }
    }

    /// The same error with what was expected.
    pub fn expecting(mut self, expected: impl Into<String>) -> FilterError {
        self.expected = Some(expected.into());
        self
    }

    /// The line of `source` with the mistake, and a caret under it, for a terminal (two lines, no newline at the
    /// end). Tabs keep their place so the caret lines up.
    pub fn caret(&self, source: &str) -> String {
        let text = source
            .split('\n')
            .nth(self.line.saturating_sub(1))
            .unwrap_or_default();
        let pad: String = text
            .chars()
            .take(self.column.saturating_sub(1))
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        format!("{text}\n{pad}^")
    }
}
