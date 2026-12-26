// Copyright (c) 2026 the Sarita project authors

//! Comments while lexing: ordinary ones are skipped, documentation comments (`/// …` lines, `/** … */` blocks) go to
//! the token after them. The rules are those of scenario files.

use super::Lexer;

/// A documentation comment.
#[derive(Debug)]
pub(super) struct Documentation {
    /// The text, without markers and decoration.
    pub(super) text: String,
    /// For the `///` form, its last line so far (the next line may continue it).
    last_line: Option<usize>,
}

impl Lexer<'_> {
    pub(super) fn skip_space_and_comments(&mut self) {
        loop {
            match (self.peek(0), self.peek(1)) {
                (Some(c), _) if c.is_whitespace() => {
                    self.bump();
                }
                (Some('/'), Some('/')) => self.line_comment(),
                (Some('/'), Some('*')) => self.block_comment(),
                _ => return,
            }
        }
    }

    fn line_comment(&mut self) {
        let (line_number, from) = (self.place.line, self.index);
        let documents = self.starts_documentation_line();
        while self.peek(0).is_some_and(|c| c != '\n') {
            self.bump();
        }
        if !documents {
            return;
        }
        let line = self.text(from.saturating_add(3), self.index);
        let line = line.trim_end_matches('\r');
        let line = line.strip_prefix(' ').unwrap_or(line);
        match &mut self.documentation {
            Some(open) if open.last_line.map(|n| n.saturating_add(1)) == Some(line_number) => {
                open.text.push('\n');
                open.text.push_str(line);
                open.last_line = Some(line_number);
            }
            nearer => {
                *nearer = Some(Documentation {
                    text: line.to_owned(),
                    last_line: Some(line_number),
                });
            }
        }
    }

    fn block_comment(&mut self) {
        let (start, from) = (self.place, self.index);
        let documents = self.peek(2) == Some('*') && !matches!(self.peek(3), Some('*' | '/'));
        self.bump();
        self.bump();
        while !self.starts_with("*/") {
            if self.bump().is_none() {
                self.issues
                    .add_expecting(start, "unterminated comment", "`*/`");
                return;
            }
        }
        let to = self.index;
        self.bump();
        self.bump();
        if documents {
            self.documentation = Some(Documentation {
                text: block_text(&self.text(from.saturating_add(3), to)),
                last_line: None,
            });
        }
    }

    /// Exactly three slashes with only white space before them on the line.
    fn starts_documentation_line(&self) -> bool {
        let slashes = (0..4).take_while(|i| self.peek(*i) == Some('/')).count();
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
