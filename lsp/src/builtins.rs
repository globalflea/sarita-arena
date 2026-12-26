// Copyright (c) 2026 the Sarita project authors

//! Built-in `.arena` documentation strings and contextual keyword tables for hover and completion.

/// Contextual words recognized by `.arena` scenario, environment, and suite parsers.
pub const CONTEXTUAL_WORDS: &[&str] = &[
    "environment",
    "suite",
    "uut",
    "adapter",
    "proxy",
    "broker",
    "expect",
    "require",
    "delivery",
    "where",
    "times",
    "atLeast",
    "atMost",
    "as",
    "else",
    "fail",
    "contains",
    "matches",
    "log",
    "shell",
    "http",
];

/// Built-in expression roots and properties suggested in completion lists.
pub const BUILTIN_PATHS: &[&str] = &[
    "Arena.Time",
    "Event.Type",
    "Event.Source",
    "Event.Destination",
    "Event.Data",
    "Event.Payload",
    "Shared",
];

/// Hover markdown for built-in `.arena` paths, functions, and top-level constructs.
pub fn builtin_hover(name: &str) -> Option<&'static str> {
    Some(match name {
        "Arena.Time" => "**`Arena.Time`** — Current virtual time in microseconds.",
        "Event.Type" => "**`Event.Type`** — Current message/frame event type string.",
        "Event.Source" => {
            "**`Event.Source`** — Sending node name of the current delivery or frame."
        }
        "Event.Destination" => {
            "**`Event.Destination`** — Receiving node name of the current delivery."
        }
        "Event.Data" => {
            "**`Event.Data`** — Structured JSON payload value of the current delivery or frame."
        }
        "Event.Payload" => "**`Event.Payload`** — Raw text form of the current payload.",
        "Event.Delivery" => {
            "**`Event.Delivery`** — Boolean in invariants: `true` for delivery frames."
        }
        "Shared" => {
            "**`Shared[\"Node\"].field`** — Scenario blackboard keyed by writing actor (`Coordinator` for scenario rules)."
        }
        "math.abs" => "**`math.abs(x)`** — Absolute value of an integer or real expression.",
        "expect" => {
            "**`expect`** — Soft runtime expectation (`delivery`, `no delivery`, `response`, or `that`)."
        }
        "require" => {
            "**`require`** — Hard runtime expectation that aborts the scenario immediately on failure."
        }
        "chaos" => {
            "**`chaos`** — Injects deterministic network, message, process, or device faults."
        }
        "invariants" => {
            "**`invariants`** — Temporal trace assertions (`always`, `response`, `eventually`, `scoped`)."
        }
        _ => return None,
    })
}
