// Copyright (c) 2026 the Sarita project authors

//! Comments while lexing: ordinary ones are skipped, documentation comments (`/// …` lines, `/** … */` blocks) are
//! kept beside the tokens with the token they come before.

use super::Lexer;
use crate::lang::error::{Position, SyntaxError, SyntaxErrorKind};

/// One documentation comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DocComment {
    /// The text, without markers and decoration.
    pub(crate) text: String,
    /// Where the comment starts.
    pub(crate) position: Position,
    /// The index of the first token after it.
    pub(crate) before_token: usize,
    /// For the `///` form, the line of its last line so far (the next line may continue it).
    last_line: Option<usize>,
}

impl Lexer<'_> {
    /// At `//` or `#`: a comment to the end of the line.
    pub(super) fn line_comment(&mut self, before_token: usize) {
        let (start, from) = (self.position, self.index);
        let documents = self.starts_documentation_line();
        while self.peek_at(0).is_some_and(|c| c != '\n') {
            self.bump();
        }
        if !documents {
            self.ordinary.get_or_insert(start);
            return;
        }
        let line = self.text(from.saturating_add(3), self.index);
        let line = line.trim_end_matches('\r');
        let line = line.strip_prefix(' ').unwrap_or(line);
        if let Some(last) = self.documentation.last_mut()
            && last.last_line.map(|n| n.saturating_add(1)) == Some(start.line)
        {
            last.text.push('\n');
            last.text.push_str(line);
            last.last_line = Some(start.line);
            return;
        }
        self.documentation.push(DocComment {
            text: line.to_owned(),
            position: start,
            before_token,
            last_line: Some(start.line),
        });
    }

    /// At `/*`: a comment to the next `*/`.
    pub(super) fn block_comment(&mut self, before_token: usize) -> Result<(), SyntaxError> {
        let (start, from) = (self.position, self.index);
        let documents =
            self.peek_at(2) == Some('*') && !matches!(self.peek_at(3), Some('*' | '/') | None);
        self.skip_block_comment(start)?;
        if documents {
            let inner = self.text(from.saturating_add(3), self.index.saturating_sub(2));
            self.documentation.push(DocComment {
                text: block_text(&inner),
                position: start,
                before_token,
                last_line: None,
            });
        } else {
            self.ordinary.get_or_insert(start);
        }
        Ok(())
    }

    /// Exactly three slashes with only white space before them on the line.
    fn starts_documentation_line(&self) -> bool {
        let slashes = (0..4).take_while(|i| self.peek_at(*i) == Some('/')).count();
        let before = self.chars.get(..self.index).unwrap_or_default();
        slashes == 3
            && before
                .iter()
                .rev()
                .take_while(|c| **c != '\n')
                .all(|c| c.is_whitespace())
    }

    fn text(&self, from: usize, to: usize) -> String {
        self.chars
            .get(from..to)
            .unwrap_or_default()
            .iter()
            .collect()
    }

    fn skip_block_comment(&mut self, start: Position) -> Result<(), SyntaxError> {
        self.bump();
        self.bump();
        loop {
            match (self.peek_at(0), self.peek_at(1)) {
                (Some('*'), Some('/')) => {
                    self.bump();
                    self.bump();
                    return Ok(());
                }
                (Some(_), Some(_)) => {
                    self.bump();
                }
                _ => return Err(self.error(start, SyntaxErrorKind::UnterminatedComment)),
            }
        }
    }
}

/// The text between `/**` and `*/`: without the leading ` * ` decoration when every non-blank line after the first
/// has one, and without the indentation those lines share. Blank lines are kept (as empty lines), except the rest
/// of the lines that hold the markers.
fn block_text(inner: &str) -> String {
    let mut rest: Vec<&str> = inner
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    if let Some(last) = rest.last_mut() {
        *last = last.trim_end();
    }
    let first = rest.remove(0).trim_start(); // `split` gives at least one line
    if rest.last().is_some_and(|line| line.is_empty()) {
        rest.pop();
    }
    if let Some(plain) = rest.iter().map(|line| undecorated(line)).collect() {
        rest = plain;
    }
    let indentation = shared_indentation(&rest);
    let mut lines = Vec::new();
    if !first.is_empty() || rest.is_empty() {
        lines.push(first);
    }
    // A blank line may be shorter than the indentation: it becomes empty.
    lines.extend(rest.iter().map(|line| match line.trim() {
        "" => "",
        _ => line.get(indentation..).unwrap_or(line),
    }));
    lines.join("\n")
}

/// `line` without its ` *` (a blank line as it is); `None` when it has none. `**bold**` is not a decoration.
fn undecorated(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return Some("");
    }
    trimmed
        .strip_prefix('*')
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// The length in bytes of the white space every non-blank line starts with.
fn shared_indentation(lines: &[&str]) -> usize {
    let mut shared: Option<&str> = None;
    for line in lines.iter().filter(|line| !line.trim().is_empty()) {
        let own = line.strip_suffix(line.trim_start()).unwrap_or_default();
        let length = match shared {
            None => own.len(),
            Some(so_far) => so_far
                .chars()
                .zip(own.chars())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum(),
        };
        shared = own.get(..length);
    }
    shared.map_or(0, str::len)
}
