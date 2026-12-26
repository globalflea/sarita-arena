// Copyright (c) 2026 the Sarita project authors

//! `trace <file.jsonl> [--where <expr>] [--json]`: the frames of a trace, filtered by a filter expression; and
//! `filter <expr> [--json]`: checks an expression and prints its normal form (or its tree as JSON). A bad expression
//! is printed with a caret under the mistake, exit code 2 (guide 17, "Filter expressions").

use sarita_arena::contract::read_frames;
use sarita_arena::filter::{Filter, FilterError};
use sarita_arena::trace::{Frame, class_of};

use crate::args::{Parsed, Spec};
use crate::out::{err, out};
use crate::{EXIT_ERROR, EXIT_PASSED};

/// The options of `trace`.
pub const TRACE_SPEC: Spec = Spec {
    command: "trace",
    values: &["--where"],
    flags: &["--json"],
};

/// The options of `filter`.
pub const FILTER_SPEC: Spec = Spec {
    command: "filter",
    values: &[],
    flags: &["--json"],
};

/// Lists the frames of `file` that `--where` matches (all without it): one line each, `n  time  source  type
/// class  payload` (the payload on one line), or with `--json` the file's lines as they are. A count goes to
/// stderr. Exit codes: 0 listed (also when nothing matches), 2 a bad expression or a file that is not a trace.
pub fn run(file: &str, parsed: &Parsed) -> u8 {
    let filter = match parsed.value("--where").map(|text| parse(text, "--where")) {
        None => None,
        Some(Ok(filter)) => Some(filter),
        Some(Err(code)) => return code,
    };
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) => {
            err(&format!("❌ Cannot read '{file}': {error}"));
            return EXIT_ERROR;
        }
    };
    let frames = match read_frames(&text) {
        Ok(frames) => frames,
        Err(why) => {
            err(&format!("❌ '{file}' is not a trace: {why}"));
            return EXIT_ERROR;
        }
    };
    let lines = text.split('\n').filter(|line| !line.is_empty());
    let mut shown = 0usize;
    for (frame, line) in frames.iter().zip(lines) {
        if filter.as_ref().is_some_and(|f| !f.matches(frame)) {
            continue;
        }
        shown = shown.saturating_add(1);
        if parsed.flag("--json") {
            out(line);
        } else {
            out(&row(frame));
        }
    }
    err(&format!("{shown} of {} frames", frames.len()));
    EXIT_PASSED
}

/// Checks `expression` and prints its normal form (`--json`: its tree). Exit codes: 0 good, 2 a mistake.
pub fn filter(expression: &str, parsed: &Parsed) -> u8 {
    match parse(expression, "filter") {
        Ok(filter) if parsed.flag("--json") => {
            out(&serde_json::to_string_pretty(&filter.to_json()).unwrap_or_default());
            EXIT_PASSED
        }
        Ok(filter) => {
            out(&filter.to_string());
            EXIT_PASSED
        }
        Err(code) => code,
    }
}

/// The filter, or the error printed (with a caret) and exit code 2.
fn parse(expression: &str, what: &str) -> Result<Filter, u8> {
    Filter::parse(expression).map_err(|error| {
        err(&describe(expression, what, &error));
        EXIT_ERROR
    })
}

/// `❌ Bad filter expression (what): …`, then the line of the mistake and a caret, indented.
pub fn describe(expression: &str, what: &str, error: &FilterError) -> String {
    let caret = error
        .caret(expression)
        .lines()
        .map(|line| format!("   {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("❌ Bad filter expression ({what}): {error}\n{caret}")
}

/// One frame on one line.
fn row(frame: &Frame) -> String {
    let micros = frame.timestamp.as_micros();
    let payload = frame
        .payload
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!(
        "{:>5}  {}.{:06}s  {}  {}  {}  {payload}",
        frame.sequence_id,
        micros / 1_000_000,
        micros % 1_000_000,
        frame.source_node,
        frame.event_type,
        class_of(&frame.event_type).as_str(),
    )
}
