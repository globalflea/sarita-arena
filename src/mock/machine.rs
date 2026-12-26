// Copyright (c) 2026 the Sarita project authors

//! A `defineMachine` spec compiled to GRL (Swift `MachineCompiler`, guide 14.2): one rule per transition, in
//! declaration order with decreasing salience (earlier transitions win), each ending with `Complete()`.
//!
//! Fixed against Swift: states whose names map to the same identifier (`Idle-A`, `Idle_A`) get distinct rule
//! names instead of colliding; source lines are searched outside comments; a `record: []` or a `set` key that is
//! not a GRL identifier is an error instead of a crash or broken GRL.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::RESERVED_FACTS;
use super::machine_grl::{delay, grl_value, is_identifier, quote};
use super::machine_source::SourceLines;
use crate::value::Value;

/// The GRL of a machine, its initial state, and rule → `file:line` of the transition it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledMachine {
    /// The rules.
    pub grl: String,
    /// `initial`, if given.
    pub initial: Option<String>,
    /// Rule name → `file.mjs:line`, when the line was found.
    pub rule_sources: BTreeMap<String, String>,
}

/// Compiles `machine` (the spec without functions and handlers) from file `file_name` whose source is `source`.
///
/// # Errors
/// `defineMachine: …`: no states, an unknown initial state or target, an event key of no known form, a
/// transition that is not an object, or a malformed member.
pub fn compile_machine(
    machine: &Value,
    file_name: &str,
    source: Option<&str>,
) -> Result<CompiledMachine, String> {
    let invalid = |why: String| format!("defineMachine: {why}");
    let Some(Value::Object(states)) = machine.get("states") else {
        return Err(invalid("no 'states'".into()));
    };
    let initial = machine
        .get("initial")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(initial) = &initial
        && !states.contains_key(initial)
    {
        return Err(invalid(format!(
            "initial state '{initial}' is not in 'states'"
        )));
    }
    let lines = SourceLines::new(source);
    let mut order: Vec<&String> = states.keys().collect();
    order.sort_by_key(|state| {
        (
            lines.find(state, None).unwrap_or(usize::MAX),
            (*state).clone(),
        )
    });
    let identifiers = identifiers(&order);
    let mut rules = Vec::new();
    let mut sources = BTreeMap::new();
    let mut salience: i64 = 10_000;
    for state in order {
        let Some(Value::Object(on)) = states.get(state).and_then(|s| s.get("on")) else {
            continue;
        };
        let state_line = lines.find(state, None);
        let mut events: Vec<&String> = on.keys().collect();
        events.sort_by_key(|event| {
            (
                lines.find(event, state_line).unwrap_or(usize::MAX),
                (*event).clone(),
            )
        });
        let base = identifiers.get(state.as_str()).cloned().unwrap_or_default();
        for (i, event) in events.into_iter().enumerate() {
            let place = format!("{state} → {event}");
            let Some(Value::Object(transition)) = on.get(event) else {
                return Err(invalid(format!("{place}: not an object")));
            };
            let target = transition.get("target").and_then(Value::as_str);
            if let Some(target) = target
                && !states.contains_key(target)
            {
                return Err(invalid(format!(
                    "{place}: target '{target}' is not in 'states'"
                )));
            }
            let name = format!("{base}_{i}");
            let mut condition = format!(
                "state == {} && {}",
                quote(state),
                trigger(event, state).map_err(invalid)?
            );
            if let Some(extra) = transition.get("when").and_then(Value::as_str) {
                let _ = write!(condition, " && ({extra})");
            }
            let actions = actions(transition, &place).map_err(invalid)?;
            let description = match target {
                Some(target) => format!("{state}: {event} -> {target}"),
                None => format!("{state}: {event}"),
            };
            let mut rule = format!(
                "rule {name} {} salience {salience} {{\n    when\n        {condition}\n    then\n",
                quote(&description)
            );
            for action in actions {
                let _ = writeln!(rule, "        {action}");
            }
            rule.push_str("        Complete();\n}");
            rules.push(rule);
            salience = salience.saturating_sub(1);
            if let Some(line) = lines.find(event, state_line) {
                sources.insert(name, format!("{file_name}:{line}"));
            }
        }
    }
    Ok(CompiledMachine {
        grl: format!("{}\n", rules.join("\n\n")),
        initial,
        rule_sources: sources,
    })
}

/// Each state's rule-name stem: its letters and digits with `_` for anything else (`S` in front if it does not
/// start with a letter); a stem already taken by another state gets `_2`, `_3`, … (Swift let them collide).
fn identifiers<'a>(states: &[&'a String]) -> BTreeMap<&'a str, String> {
    let plain: Vec<String> = states.iter().map(|s| identifier(s)).collect();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut out = BTreeMap::new();
    for (state, stem) in states.iter().zip(plain.iter()) {
        let mut candidate = stem.clone();
        let mut n = 2u64;
        while taken.contains(&candidate) || (candidate != *stem && plain.contains(&candidate)) {
            candidate = format!("{stem}_{n}");
            n = n.saturating_add(1);
        }
        taken.insert(candidate.clone());
        out.insert(state.as_str(), candidate);
    }
    out
}

fn identifier(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| {
            if c.is_alphabetic() || c.is_numeric() {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.chars().next().is_some_and(char::is_alphabetic) {
        cleaned
    } else {
        format!("S{cleaned}")
    }
}

fn trigger(event: &str, state: &str) -> Result<String, String> {
    if event == "start" {
        return Ok("start == true".into());
    }
    if let Some(timer) = event.strip_prefix("timer:") {
        return Ok(format!("timer.name == {}", quote(timer)));
    }
    if let Some(kind) = event.strip_prefix("event:") {
        return Ok(format!("event.type == {}", quote(kind)));
    }
    if event == "response" {
        return Ok("response.status > 0".into());
    }
    if let Some(tag) = event.strip_prefix("response:") {
        return Ok(format!("response.tag == {}", quote(tag)));
    }
    let parts: Vec<&str> = event.splitn(2, ' ').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [method, path] if method.chars().all(char::is_alphabetic) && path.starts_with('/') => {
            Ok(format!(
                "request.method == {} && MatchPath(request.path, {})",
                quote(&method.to_uppercase()),
                quote(path)
            ))
        }
        _ => Err(format!(
            "{state}: event '{event}' (use \"METHOD /path\", \"timer:NAME\", \"event:TYPE\", \"response\", \"response:TAG\" or \"start\")"
        )),
    }
}

fn actions(t: &crate::value::Object, place: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let list = |v: &Value| -> Vec<Value> {
        match v {
            Value::Array(items) => items.clone(),
            other => vec![other.clone()],
        }
    };
    if let Some(respond) = t.get("respond") {
        let items = list(respond);
        let Some(status) = items.first().filter(|s| s.as_integer().is_some()) else {
            return Err(format!("{place}: respond needs a status"));
        };
        let body = items.get(1).map_or_else(|| "{}".to_owned(), grl_value);
        let delay = items.get(2).map_or_else(|| "0".to_owned(), delay);
        out.push(format!("Respond({}, {body}, {delay});", grl_value(status)));
    }
    if let Some(send) = t.get("send") {
        let sends = match send {
            Value::Array(items) if matches!(items.first(), Some(Value::Array(_))) => items.clone(),
            other => vec![other.clone()],
        };
        for item in sends {
            let Value::Array(parts) = item else {
                return Err(format!("{place}: send is [target, type, payload, delayMs]"));
            };
            let (Some(target), Some(kind)) = (parts.first(), parts.get(1)) else {
                return Err(format!("{place}: send is [target, type, payload, delayMs]"));
            };
            let payload = parts.get(2).map_or_else(|| "{}".to_owned(), grl_value);
            let wait = parts.get(3).map_or_else(|| "0".to_owned(), delay);
            out.push(format!(
                "Send({}, {}, {payload}, {wait});",
                grl_value(target),
                grl_value(kind)
            ));
        }
    }
    if let Some(request) = t.get("request") {
        let usage =
            || format!("{place}: request is [target, method, path, body, headers, delayMs, tag]");
        let Value::Array(parts) = request else {
            return Err(usage());
        };
        let [target, method, path, rest @ ..] = parts.as_slice() else {
            return Err(usage());
        };
        let mut arguments: Vec<String> =
            [target, method, path].into_iter().map(grl_value).collect();
        arguments.extend(rest.iter().map(grl_value));
        out.push(format!("Request({});", arguments.join(", ")));
    }
    if let Some(timer) = t.get("startTimer") {
        let Value::Array(parts) = timer else {
            return Err(format!("{place}: startTimer is [name, delayMs]"));
        };
        let [name, wait] = parts.as_slice() else {
            return Err(format!("{place}: startTimer is [name, delayMs]"));
        };
        out.push(format!("StartTimer({}, {});", grl_value(name), delay(wait)));
    }
    if t.get("noAnswer") == Some(&Value::Boolean(true)) {
        out.push("NoAnswer();".to_owned());
    }
    if t.get("closeConnection") == Some(&Value::Boolean(true)) {
        out.push("CloseConnection();".to_owned());
    }
    if let Some(cancel) = t.get("cancelTimer") {
        out.push(format!("CancelTimer({});", grl_value(cancel)));
    }
    if let Some(handle) = t.get("handle") {
        let parts: Vec<String> = list(handle).iter().map(grl_value).collect();
        out.push(format!("Handle({});", parts.join(", ")));
    }
    if let Some(record) = t.get("record") {
        let parts = list(record);
        let Some(kind) = parts.first() else {
            return Err(format!("{place}: record is [type, payload]"));
        };
        let payload = parts.get(1).map_or_else(|| "{}".to_owned(), grl_value);
        out.push(format!("Record({}, {payload});", grl_value(kind)));
    }
    if let Some(barrier) = t.get("arrive") {
        out.push(format!("Arrive({});", grl_value(barrier)));
    }
    if let Some(text) = t.get("log") {
        out.push(format!("Log({});", grl_value(text)));
    }
    if let Some(Value::Object(facts)) = t.get("set") {
        for (fact, value) in facts {
            if RESERVED_FACTS.contains(&fact.as_str()) {
                return Err(format!("{place}: cannot set '{fact}'"));
            }
            if !is_identifier(fact) {
                return Err(format!("{place}: cannot set '{fact}' (not a fact name)"));
            }
            out.push(format!("{fact} = {};", grl_value(value)));
        }
    }
    if let Some(target) = t.get("target").and_then(Value::as_str) {
        out.push(format!("state = {};", quote(target)));
    }
    Ok(out)
}
