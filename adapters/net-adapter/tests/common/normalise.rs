// Copyright (c) 2026 the Sarita project authors

//! What must differ between a run with the built-in transports and one through the net adapter, and nothing else,
//! is taken out before comparing:
//! - frames of the adapter itself (its log lines, the clock line), and each frame's `timestamp`, `sourceTime`,
//!   `checksum`, `id` and `sequenceID` (numbering shifts by the adapter's frames; the checksum covers the times);
//! - the `date` header of HTTP answers, clock times and durations in text (`00:00:01.234`, `12 ms`), and times in
//!   the report (`timeMicros`);
//! - `totalEvents` of the report (it counts the adapter's frames);
//! - JUnit `time` and `timestamp` attributes;
//! - the order of `UUT_LOG` lines relative to other frames (a process's output reaches the run on its own path, in
//!   both kinds of run); each source's lines are compared in order;
//! - the place of a stall's `FAULT_APPLIED` frame: a stall applied at the adapter holds the message there, so Arena
//!   records the frame when the message arrives, at the end of the hold, not at its start;
//!   the frames themselves are compared;
//! - the run's numbers of requests from outside (`"exchange": 1099511627778`, from 2^40 up): a mock's own message
//!   through an adapter takes a number for its `traceparent` whatever its protocol, a built-in MQTT mock's does not,
//!   so later numbers can be one higher; they are compared by order of first appearance (they only pair a request
//!   with its answer);
//! - `waitedMs` of a `CLIENT_GAVE_UP` (a measured time), and the place of `CLIENT_GAVE_UP` frames and their
//!   deliveries: a stall applied at the adapter holds a request there, so Arena learns of it, and of its client
//!   giving up, only at the end of the hold; they are compared in order among themselves;
//! - frame numbers in the report (`frames: [13]`) are compared as positions among the ordered frames (a log line or
//!   a stall's frame as "elsewhere").
//!
//! Frame types, sources, targets, payloads and their order, verdicts, failures and exit codes are compared as they
//! are.

use std::collections::BTreeMap;

use regex::Regex;
use serde_json::Value;

use super::Outcome;
use super::numbers::{renumber, renumber_exchanges};

fn mask(text: &str) -> String {
    let clock = Regex::new(r"\d\d:\d\d:\d\d\.\d{3}").unwrap();
    let duration = Regex::new(r"\b\d+(\.\d+)?\s?(ms|s|µs)\b").unwrap();
    let date = Regex::new(r#""date":"[^"]*""#).unwrap();
    let waited = Regex::new(r#"waitedMs\\?":\d+"#).unwrap();
    let text = waited.replace_all(text, r#"waitedMs":D"#);
    let text = clock.replace_all(&text, "T");
    let text = duration.replace_all(&text, "D");
    date.replace_all(&text, r#""date":"…""#).into_owned()
}

fn masked(value: &mut Value) {
    match value {
        Value::String(text) => *text = mask(text),
        Value::Array(items) => items.iter_mut().for_each(masked),
        Value::Object(fields) => {
            fields.retain(|key, _| !key.ends_with("Micros"));
            fields.values_mut().for_each(masked);
        }
        _ => {}
    }
}

/// The JSON report a `run --report json` printed (after the console lines).
fn report(stdout: &str) -> Value {
    let start = stdout
        .find("\n{")
        .map(|i| i + 1)
        .or_else(|| stdout.starts_with('{').then_some(0));
    let mut value = start
        .and_then(|i| serde_json::from_str(&stdout[i..]).ok())
        .unwrap_or_else(|| Value::String(format!("no report: {}", mask(stdout))));
    if let Value::Object(fields) = &mut value {
        fields.remove("totalEvents");
    }
    masked(&mut value);
    value
}

/// A trace without the adapter's frames: the other frames in order, each source's log lines, the stalls' fault
/// frames, and each frame's position among them by its `sequenceID`.
struct Frames {
    order: Vec<Value>,
    logs: BTreeMap<String, Vec<Value>>,
    stalls: Vec<Value>,
    positions: BTreeMap<u64, u64>,
}

fn frames(trace: &str, adapter: &str) -> Frames {
    let (mut order, mut logs) = (Vec::new(), BTreeMap::<String, Vec<Value>>::new());
    let (mut stalls, mut positions) = (Vec::new(), BTreeMap::new());
    let mut exchanges = BTreeMap::new();
    for line in trace.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(Value::Object(mut frame)) = serde_json::from_str::<Value>(line) else {
            order.push(Value::String(format!("unreadable frame: {line}")));
            continue;
        };
        let source = frame
            .get("sourceNode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if source == adapter {
            continue;
        }
        let seq = frame.get("sequenceID").and_then(Value::as_u64);
        for key in ["timestamp", "sourceTime", "checksum", "id", "sequenceID"] {
            frame.remove(key);
        }
        if let Some(Value::String(payload)) = frame.get_mut("payload") {
            *payload = renumber_exchanges(payload, &mut exchanges);
        }
        let mut frame = Value::Object(frame);
        masked(&mut frame);
        let kind = frame.get("eventType").and_then(Value::as_str);
        let payload = frame.get("payload").and_then(Value::as_str).unwrap_or("");
        let gave_up = kind == Some("CLIENT_GAVE_UP")
            || (kind == Some("DELIVERED") && payload.contains(r#""type":"CLIENT_GAVE_UP""#));
        if kind == Some("UUT_LOG") {
            logs.entry(source).or_default().push(frame);
        } else if gave_up {
            logs.entry("CLIENT_GAVE_UP".into()).or_default().push(frame);
        } else if kind == Some("FAULT_APPLIED") && payload.starts_with("stall|") {
            stalls.push(frame);
        } else {
            if let Some(seq) = seq {
                positions.insert(seq, order.len() as u64);
            }
            order.push(frame);
        }
    }
    stalls.sort_by_key(Value::to_string);
    Frames {
        order,
        logs,
        stalls,
        positions,
    }
}

fn junit(text: &str) -> String {
    let times = Regex::new(r#"\s(time|timestamp)="[^"]*""#).unwrap();
    mask(&times.replace_all(text, ""))
}

/// Where two values first differ (`failures[0].message: "…" vs "…"`).
fn first_difference(a: &Value, b: &Value, at: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
            keys.into_iter().find_map(|k| {
                let (p, q) = (
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                );
                first_difference(p, q, &format!("{at}.{k}"))
            })
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (p, q))| first_difference(p, q, &format!("{at}[{i}]"))),
        _ if a == b => None,
        _ => Some(format!("{at}: {} vs {}", brief(a), brief(b))),
    }
}

fn brief(value: &Value) -> String {
    let text = value.to_string();
    text.chars().take(400).collect()
}

/// Every difference between a built-in run `x` and a net adapter run `y` (adapter block `adapter`).
pub fn differences(x: &Outcome, y: &Outcome, adapter: &str) -> Vec<String> {
    let mut diffs = Vec::new();
    if x.code != y.code {
        diffs.push(format!(
            "exit code {:?} vs {:?}\n--- built-in:\n{}{}\n--- net:\n{}{}",
            x.code, y.code, x.stdout, x.stderr, y.stdout, y.stderr
        ));
    }
    let (fx, fy) = (frames(&x.trace, adapter), frames(&y.trace, adapter));
    let (mut rx, mut ry) = (report(&x.stdout), report(&y.stdout));
    renumber(&mut rx, &fx.positions);
    renumber(&mut ry, &fy.positions);
    if rx != ry {
        let place = first_difference(&rx, &ry, "report").unwrap_or_default();
        diffs.push(format!("report differs at {place}"));
    }
    if fx.order.len() != fy.order.len() {
        diffs.push(format!(
            "{} frames vs {} (logs aside)",
            fx.order.len(),
            fy.order.len()
        ));
    }
    for (i, (a, b)) in fx.order.iter().zip(&fy.order).enumerate() {
        if a != b {
            diffs.push(format!(
                "frame {i}\n  built-in: {}\n  net:      {}",
                brief(a),
                brief(b)
            ));
            break;
        }
    }
    if fx.logs != fy.logs {
        diffs.push(format!(
            "log lines\n  built-in: {:?}\n  net:      {:?}",
            fx.logs, fy.logs
        ));
    }
    if fx.stalls != fy.stalls {
        diffs.push(format!(
            "stall frames\n  built-in: {:?}\n  net:      {:?}",
            fx.stalls, fy.stalls
        ));
    }
    if junit(&x.junit) != junit(&y.junit) {
        diffs.push(format!(
            "JUnit\n  built-in: {}\n  net:      {}",
            junit(&x.junit),
            junit(&y.junit)
        ));
    }
    diffs
}

/// A suite's console lines without those about where nodes live (listeners, adapters, readiness).
fn suite_lines(stdout: &str) -> Vec<String> {
    let skip = ["│", "Mock listener", "MQTT mock", "UUT ready", "Adapter"];
    stdout
        .lines()
        .filter(|line| !skip.iter().any(|s| line.contains(s)))
        .map(mask)
        .collect()
}

/// Every difference between a built-in suite `x` and a net adapter suite `y` (exit code, console, JUnit).
pub fn suite_differences(x: &Outcome, y: &Outcome) -> Vec<String> {
    let mut diffs = Vec::new();
    if x.code != y.code {
        diffs.push(format!("exit code {:?} vs {:?}", x.code, y.code));
    }
    let (sx, sy) = (suite_lines(&x.stdout), suite_lines(&y.stdout));
    if sx != sy {
        diffs.push(format!(
            "console\n--- built-in:\n{}\n--- net:\n{}",
            sx.join("\n"),
            sy.join("\n")
        ));
    }
    let (jx, jy) = (junit(&x.junit), junit(&y.junit));
    // The suite's name differs by design (", through the net adapter"); the cases must not.
    let cases = |j: &str| -> Vec<String> {
        Regex::new(r#"<testcase[^>]*name="([^"]*)"|<(failure|error|flakyFailure|rerunFailure)[ >]"#)
            .unwrap()
            .captures_iter(j)
            .map(|c| c.get(0).map_or("", |m| m.as_str()).to_owned())
            .collect()
    };
    if cases(&jx) != cases(&jy) {
        diffs.push(format!(
            "JUnit cases\n  built-in: {:?}\n  net:      {:?}",
            cases(&jx),
            cases(&jy)
        ));
    }
    if x.stderr.contains("left running") || y.stderr.contains("left running") {
        diffs.push("processes left running".into());
    }
    diffs
}
