// Copyright (c) 2026 the Sarita project authors

//! An armed `expect` / `require` waiting for deliveries, a response or its deadline.

use super::state::ActionPath;
use crate::VirtualTime;
use crate::lang::ast::{DeliveryPattern, ExpectCount, Expectation};
use crate::plan::RuleId;

/// What a matching delivery decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Outcome {
    Met,
    Failed(String),
}

#[derive(Debug, Clone)]
pub(super) struct Watcher<'p> {
    pub(super) id: u64,
    pub(super) expectation: &'p Expectation,
    pub(super) hard: bool,
    pub(super) label: Option<&'p str>,
    /// The `expect` action (its location in failures).
    pub(super) path: ActionPath,
    pub(super) rule: Option<RuleId>,
    pub(super) deadline: Option<VirtualTime>,
    /// Matching deliveries so far (one pattern), or steps passed so far (a `then` sequence).
    pub(super) matched: u64,
    pub(super) frames: Vec<u64>,
    pub(super) match_times: Vec<VirtualTime>,
}

impl<'p> Watcher<'p> {
    /// The verdict when the window closes (or the run ends) with no earlier decision: `None` is met.
    pub(super) fn verdict_at_close(&self) -> Option<String> {
        let matched = self.matched;
        match self.expectation {
            Expectation::Delivery {
                patterns,
                count,
                negated,
                ..
            } => {
                if *negated {
                    return None;
                }
                if patterns.len() > 1 {
                    return Some(format!(
                        "only {matched} of {} steps happened in order",
                        patterns.len()
                    ));
                }
                match *count {
                    ExpectCount::AtLeast(n) => (matched < u64::from(n))
                        .then(|| format!("matched {matched} time(s), wanted at least {n}")),
                    ExpectCount::AtMost(_) => None,
                    ExpectCount::Exactly(n) => (matched != u64::from(n))
                        .then(|| format!("matched {matched} time(s), wanted exactly {n}")),
                }
            }
            Expectation::Response { exchange, .. } => Some(format!("no response to '{exchange}'")),
            Expectation::That(_) => None,
        }
    }

    /// Records a matching delivery: met, failed, or still open (`None`).
    pub(super) fn record(&mut self, frame: u64, time: VirtualTime) -> Option<Outcome> {
        self.matched = self.matched.saturating_add(1);
        self.frames.push(frame);
        self.match_times.push(time);
        let matched = self.matched;
        let Expectation::Delivery {
            patterns,
            count,
            negated,
            ..
        } = self.expectation
        else {
            return None;
        };
        if *negated {
            return Some(Outcome::Failed("it happened".into()));
        }
        if patterns.len() > 1 {
            let steps = u64::try_from(patterns.len()).unwrap_or(u64::MAX);
            return (matched == steps).then_some(Outcome::Met);
        }
        match *count {
            ExpectCount::AtLeast(n) => (matched >= u64::from(n)).then_some(Outcome::Met),
            ExpectCount::AtMost(n) => (matched > u64::from(n))
                .then(|| Outcome::Failed(format!("matched {matched} times, wanted at most {n}"))),
            ExpectCount::Exactly(n) => (matched > u64::from(n))
                .then(|| Outcome::Failed(format!("matched {matched} times, wanted exactly {n}"))),
        }
    }

    /// The pattern the next matching delivery must satisfy.
    pub(super) fn current_pattern(&self) -> Option<&'p DeliveryPattern> {
        let Expectation::Delivery { patterns, .. } = self.expectation else {
            return None;
        };
        if patterns.len() > 1 {
            usize::try_from(self.matched)
                .ok()
                .and_then(|i| patterns.get(i))
        } else {
            patterns.first()
        }
    }

    /// The times of the matches so far: `matched at 00:00:00.103, 00:00:00.250`.
    pub(super) fn evidence(&self) -> String {
        if self.match_times.is_empty() {
            return "no matching delivery".into();
        }
        let times: Vec<String> = self.match_times.iter().map(|t| t.clock_string()).collect();
        format!("matched at {}", times.join(", "))
    }
}
