// Copyright (c) 2026 the Sarita project authors

//! What the mocks of a run exercised (guide 11.10): per template, how often each rule fired, each state was
//! entered and each transition happened, and how many inputs went unhandled.
//!
//! Counted from what the mocks did (their typed effects), not by reading frames back: a mock that records a frame
//! of type `RULE_FIRED` itself does not count as a rule firing.

use std::collections::BTreeMap;

use serde_json::{Value as Json, json};

use crate::mock::MockPlan;

/// The coverage of one mock template, summed over its instances (and over runs, when merged).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MockCoverage {
    /// Every rule of the template → how often it fired (0: never).
    pub rules: BTreeMap<String, u64>,
    /// States entered (the initial state counts once per instance) → how often.
    pub states: BTreeMap<String, u64>,
    /// `"Idle -> Moving"` → how often.
    pub transitions: BTreeMap<String, u64>,
    /// Inputs no rule handled (requests answered with `unhandledStatus` included).
    pub unhandled: u64,
    /// With a contract: every operation (`POST /devices/{id}/store`, `send JOB_DONE`) → how often it was
    /// exercised.
    pub operations: Option<BTreeMap<String, u64>>,
    /// Rule → `file:line` (`defineMachine` mocks).
    pub rule_sources: BTreeMap<String, String>,
}

impl MockCoverage {
    /// Adds `other`'s counts to these.
    pub fn merge(&mut self, other: &MockCoverage) {
        for (target, source) in [
            (&mut self.rules, &other.rules),
            (&mut self.states, &other.states),
            (&mut self.transitions, &other.transitions),
        ] {
            for (key, n) in source {
                let count = target.entry(key.clone()).or_insert(0);
                *count = count.saturating_add(*n);
            }
        }
        self.unhandled = self.unhandled.saturating_add(other.unhandled);
        if let Some(theirs) = &other.operations {
            let mine = self.operations.get_or_insert_with(BTreeMap::new);
            for (key, n) in theirs {
                let count = mine.entry(key.clone()).or_insert(0);
                *count = count.saturating_add(*n);
            }
        }
        for (rule, source) in &other.rule_sources {
            self.rule_sources
                .entry(rule.clone())
                .or_insert_with(|| source.clone());
        }
    }

    /// The contract's operations never exercised, sorted.
    pub fn never_exercised(&self) -> Vec<&str> {
        self.operations
            .iter()
            .flatten()
            .filter(|(_, n)| **n == 0)
            .map(|(key, _)| key.as_str())
            .collect()
    }

    /// The rules that never fired, sorted.
    pub fn never_fired(&self) -> Vec<&str> {
        self.rules
            .iter()
            .filter(|(_, n)| **n == 0)
            .map(|(rule, _)| rule.as_str())
            .collect()
    }
}

/// The coverage of every loaded mock template of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Template name → coverage.
    pub mocks: BTreeMap<String, MockCoverage>,
}

impl Coverage {
    /// Before the run: every rule of every loaded template at 0, the initial state once per instance.
    pub fn initial(mocks: &MockPlan) -> Coverage {
        let mut coverage = Coverage::default();
        for instance in mocks.instances.values() {
            let Some(template) = mocks.templates.get(&instance.template) else {
                continue;
            };
            let entry = coverage.mocks.entry(instance.template.clone()).or_default();
            for rule in &template.rule_names {
                entry.rules.entry(rule.clone()).or_insert(0);
            }
            entry.rule_sources.clone_from(&template.rule_sources);
            if let Some(contract) = &template.contract {
                let operations = contract
                    .operations
                    .iter()
                    .map(|op| format!("{} {}", op.method, op.path))
                    .chain(
                        contract
                            .messages
                            .iter()
                            .map(|m| format!("{} {}", m.action.as_str(), m.name)),
                    )
                    .map(|key| (key, 0))
                    .collect();
                entry.operations = Some(operations);
            }
            bump(
                entry
                    .states
                    .entry(template.declaration.initial_state().to_owned())
                    .or_insert(0),
            );
        }
        coverage
    }

    /// A rule of an instance of `template` fired.
    pub fn fired(&mut self, template: &str, rule: &str) {
        if let Some(entry) = self.mocks.get_mut(template) {
            bump(entry.rules.entry(rule.to_owned()).or_insert(0));
        }
    }

    /// An instance of `template` went from state `from` to `to`.
    pub fn changed(&mut self, template: &str, from: &str, to: &str) {
        if let Some(entry) = self.mocks.get_mut(template) {
            bump(entry.states.entry(to.to_owned()).or_insert(0));
            bump(
                entry
                    .transitions
                    .entry(format!("{from} -> {to}"))
                    .or_insert(0),
            );
        }
    }

    /// An instance of `template` exercised operation `key` of its contract.
    pub fn operation(&mut self, template: &str, key: &str) {
        if let Some(operations) = self
            .mocks
            .get_mut(template)
            .and_then(|entry| entry.operations.as_mut())
        {
            bump(operations.entry(key.to_owned()).or_insert(0));
        }
    }

    /// An instance of `template` handled an input with no rule.
    pub fn unhandled(&mut self, template: &str) {
        if let Some(entry) = self.mocks.get_mut(template) {
            bump(&mut entry.unhandled);
        }
    }

    /// Adds `other`'s counts to these (a sweep or a folder of runs).
    pub fn merge(&mut self, other: &Coverage) {
        for (template, coverage) in &other.mocks {
            self.mocks
                .entry(template.clone())
                .or_default()
                .merge(coverage);
        }
    }

    /// The JSON form of Swift's `--coverage` file: `{"mocks": {template: {ruleSources, rules, states, transitions,
    /// unhandled}}}`.
    pub fn to_json(&self) -> Json {
        let mocks: serde_json::Map<String, Json> = self
            .mocks
            .iter()
            .map(|(template, c)| {
                let mut value = json!({
                    "ruleSources": c.rule_sources,
                    "rules": c.rules,
                    "states": c.states,
                    "transitions": c.transitions,
                    "unhandled": c.unhandled,
                });
                if let (Some(operations), Some(fields)) = (&c.operations, value.as_object_mut()) {
                    fields.insert("operations".into(), json!(operations));
                }
                (template.clone(), value)
            })
            .collect();
        json!({ "mocks": mocks })
    }

    /// One block per template, as at the end of a console run.
    pub fn text(&self) -> String {
        let mut lines = Vec::new();
        for (template, c) in &self.mocks {
            let never = c.never_fired();
            let fired = c.rules.len().saturating_sub(never.len());
            let mut head = format!("  {template}: rules {fired}/{} fired", c.rules.len());
            if !never.is_empty() {
                let named: Vec<String> = never
                    .iter()
                    .map(|rule| match c.rule_sources.get(*rule) {
                        Some(source) => format!("{rule} ({source})"),
                        None => (*rule).to_owned(),
                    })
                    .collect();
                head.push_str(&format!(" · never: {}", named.join(", ")));
            }
            lines.push(head);
            lines.push(format!("    states: {}", counts(&c.states)));
            if !c.transitions.is_empty() {
                lines.push(format!("    transitions: {}", counts(&c.transitions)));
            }
            if c.unhandled > 0 {
                lines.push(format!("    unhandled inputs: {}", c.unhandled));
            }
            if let Some(operations) = &c.operations {
                let never = c.never_exercised();
                let used = operations.len().saturating_sub(never.len());
                let mut line = format!("    contract: {used}/{} operations", operations.len());
                if !never.is_empty() {
                    line.push_str(&format!(" · never: {}", never.join(", ")));
                }
                lines.push(line);
            }
        }
        lines.join("\n")
    }
}

fn bump(count: &mut u64) {
    *count = count.saturating_add(1);
}

fn counts(map: &BTreeMap<String, u64>) -> String {
    map.iter()
        .map(|(key, n)| format!("{key} ×{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}
