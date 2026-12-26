// Copyright (c) 2026 the Sarita project authors

//! The path of a field in a message, as errors show it: `items[2].x`, `["odd name"]`.

use std::fmt::Write;

/// The steps from the message to where the codec is.
#[derive(Debug, Default)]
pub(super) struct Path<'a> {
    steps: Vec<Step<'a>>,
}

#[derive(Debug)]
enum Step<'a> {
    Field(&'a str),
    Element(usize),
}

impl<'a> Path<'a> {
    pub(super) fn field(&mut self, name: Option<&'a str>) {
        self.steps.push(Step::Field(name.unwrap_or("_")));
    }

    pub(super) fn element(&mut self, index: usize) {
        self.steps.push(Step::Element(index));
    }

    pub(super) fn leave(&mut self) {
        self.steps.pop();
    }

    /// The path as text; empty for the message itself.
    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for step in &self.steps {
            match step {
                Step::Field(name) => push_name(&mut text, name),
                Step::Element(index) => {
                    let _ = write!(text, "[{index}]"); // writing to a String cannot fail
                }
            }
        }
        text
    }

    /// The path of the field `name` beside this one's children.
    pub(super) fn text_with(&self, name: &str) -> String {
        let mut text = self.text();
        push_name(&mut text, name);
        text
    }
}

fn push_name(text: &mut String, name: &str) {
    let plain = !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !plain {
        let _ = write!(text, "[{name:?}]");
    } else if text.is_empty() {
        text.push_str(name);
    } else {
        let _ = write!(text, ".{name}");
    }
}
