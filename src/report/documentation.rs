// Copyright (c) 2026 the Sarita project authors

//! Documentation comments in reports: the Markdown source text, never rendered. A blank text counts as none.

use super::{Failure, Report};

fn shown(documentation: Option<&String>) -> Option<&str> {
    documentation
        .map(String::as_str)
        .filter(|text| !text.trim().is_empty())
}

/// `text` with `margin` before every line that is not empty.
fn indented(text: &str, margin: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| match line {
            "" => String::new(),
            line => format!("{margin}{line}"),
        })
        .collect();
    lines.join("\n")
}

impl Report {
    /// The scenario's documentation comment, if it has one that is not blank.
    pub fn documentation(&self) -> Option<&str> {
        shown(self.documentation.as_ref())
    }

    /// The scenario's documentation with `margin` before each line.
    pub(super) fn documentation_block(&self, margin: &str) -> Option<String> {
        self.documentation().map(|text| indented(text, margin))
    }
}

impl Failure {
    /// The documentation comment of the failed check, barrier or invariant, if it has one that is not blank.
    pub fn documentation(&self) -> Option<&str> {
        shown(self.documentation.as_ref())
    }

    /// The documentation comment of the rule the failure names, if it has one that is not blank.
    pub fn rule_documentation(&self) -> Option<&str> {
        shown(self.rule_documentation.as_ref())
    }

    /// The failed check's documentation with `margin` before each line, to print below the failure's line.
    pub fn documentation_block(&self, margin: &str) -> Option<String> {
        self.documentation().map(|text| indented(text, margin))
    }

    /// The failure's line ([`Failure::compiler_style`]), then its documentation indented by four spaces.
    pub fn documented_style(&self) -> String {
        match self.documentation_block("    ") {
            None => self.compiler_style(),
            Some(block) => format!("{}\n{block}", self.compiler_style()),
        }
    }
}
