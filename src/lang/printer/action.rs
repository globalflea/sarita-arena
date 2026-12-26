// Copyright (c) 2026 the Sarita project authors

//! Actions, faults, expectations and invariants as `.arena` text (one line each).

use super::expr::{print_expression, quoted, real_literal};
use crate::lang::ast::{
    Action, ChaosFault, DeliveryPattern, DeviceTarget, ExpectCount, Expectation, Invariant,
    MessageFaultKind,
};

/// One action on one line, without documentation, ending with `;` (an `after` block ends with `}`).
pub fn print_action(action: &Action) -> String {
    match action {
        Action::Scene(name) => format!("scene {};", quoted(name)),
        Action::Emit(emit) => {
            let mut out = format!(
                "emit {} -> {}: {}",
                emit.source,
                emit.target,
                quoted(&emit.message)
            );
            if let Some(path) = &emit.path {
                out.push_str(&format!(" path {}", quoted(path)));
            }
            if let Some(headers) = &emit.headers {
                let fields: Vec<String> = headers
                    .iter()
                    .map(|(key, value)| format!("{}: {}", quoted(key), quoted(value)))
                    .collect();
                out.push_str(&format!(" headers {{ {} }}", fields.join(", ")));
            }
            if let Some(payload) = &emit.payload {
                out.push_str(&format!(" payload {}", print_expression(payload)));
            }
            if let Some(exchange) = &emit.exchange {
                out.push_str(&format!(" as {exchange}"));
            }
            out + ";"
        }
        Action::Share {
            payload,
            destinations,
        } => {
            let targets: Vec<String> = destinations.iter().map(ToString::to_string).collect();
            format!(
                "share {} to [{}];",
                print_expression(payload),
                targets.join(", ")
            )
        }
        Action::Arrive { actor, barrier } => format!("arrive {actor} at {};", quoted(barrier)),
        Action::Assert {
            condition,
            message: Some(message),
            ..
        } => {
            format!(
                "assert({}, {});",
                print_expression(condition),
                quoted(message)
            )
        }
        Action::Assert {
            condition,
            message: None,
            ..
        } => format!("assert({});", print_expression(condition)),
        Action::Chaos(fault) => print_fault(fault),
        Action::After { delay, actions } => {
            let inner: Vec<String> = actions.iter().map(print_action).collect();
            format!("after {delay} {{ {} }}", inner.join(" "))
        }
        Action::Log(message) => format!("log {};", quoted(message)),
        Action::Expect {
            expectation,
            hard,
            label,
            ..
        } => print_expectation(expectation, *hard, label.as_deref()),
        Action::Shell(shell) => super::outside::print_shell(shell),
        Action::Http(http) => super::outside::print_http(http),
    }
}

fn print_fault(fault: &ChaosFault) -> String {
    match fault {
        ChaosFault::Partition {
            group_a,
            group_b,
            duration,
        } => {
            format!(
                "chaos partition [{}] from [{}] for {duration};",
                group_a.join(", "),
                group_b.join(", ")
            )
        }
        ChaosFault::Drop {
            target,
            rate,
            duration,
        } => {
            format!(
                "chaos drop on {target} rate {} for {duration};",
                real_literal(*rate)
            )
        }
        ChaosFault::Crash {
            target,
            restart_after: Some(restart),
        } => {
            format!("chaos crash {target} restart after {restart};")
        }
        ChaosFault::Crash {
            target,
            restart_after: None,
        } => format!("chaos crash {target};"),
        ChaosFault::Stop {
            target,
            restart_after: Some(restart),
        } => format!("chaos stop {target} restart after {restart};"),
        ChaosFault::Stop {
            target,
            restart_after: None,
        } => format!("chaos stop {target};"),
        ChaosFault::Start { target } => format!("chaos start {target};"),
        ChaosFault::Latency {
            target,
            delay,
            duration,
        } => {
            format!("chaos latency on {target} delay {delay} for {duration};")
        }
        ChaosFault::HealAll => "chaos heal all;".to_owned(),
        ChaosFault::Message(fault) => {
            let arguments = match &fault.kind {
                MessageFaultKind::Drop { rate }
                | MessageFaultKind::Duplicate { rate }
                | MessageFaultKind::Corrupt { rate } => {
                    format!("rate {}", real_literal(*rate))
                }
                MessageFaultKind::Reorder { window } => format!("window {window}"),
                MessageFaultKind::Stall { delay } => format!("delay {delay}"),
                MessageFaultKind::Status { code, rate } if *rate == 1.0 => format!("code {code}"),
                MessageFaultKind::Status { code, rate } => {
                    format!("code {code} rate {}", real_literal(*rate))
                }
            };
            format!(
                "chaos {} {} {} {arguments} for {};",
                fault.kind.name(),
                fault.direction.as_str(),
                fault.target,
                fault.duration
            )
        }
        ChaosFault::Disconnect { target, duration } => {
            format!("chaos disconnect {target} for {duration};")
        }
        ChaosFault::Device {
            target,
            code,
            duration,
        } => {
            let who = match target {
                DeviceTarget::Node(endpoint) => endpoint.to_string(),
                DeviceTarget::Tagged { key, value } => format!("tagged {key}: {}", quoted(value)),
            };
            format!("chaos fault {who} code {} for {duration};", quoted(code))
        }
    }
}

/// `expect …;` or `require …;`, in a form that parses back to the same expectation.
pub fn print_expectation(expectation: &Expectation, hard: bool, label: Option<&str>) -> String {
    let mut out = String::from(if hard { "require " } else { "expect " });
    out.push_str(&expectation_body(expectation));
    if let Some(label) = label {
        out.push_str(&format!(" else fail {}", quoted(label)));
    }
    out + ";"
}

/// A short description for failure messages: `delivery Service -> Device1: "POST" "/x" times 2 within 1s`.
pub fn describe_expectation(expectation: &Expectation) -> String {
    expectation_body(expectation)
}

fn expectation_body(expectation: &Expectation) -> String {
    match expectation {
        Expectation::Delivery {
            patterns,
            count,
            within,
            negated,
            name,
        } => {
            let patterns: Vec<String> = patterns.iter().map(print_pattern).collect();
            let mut out = format!(
                "{}delivery {}",
                if *negated { "no " } else { "" },
                patterns.join(" then ")
            );
            match count {
                ExpectCount::AtLeast(1) => {}
                ExpectCount::AtLeast(n) => out.push_str(&format!(" atLeast {n}")),
                ExpectCount::AtMost(n) => out.push_str(&format!(" atMost {n}")),
                ExpectCount::Exactly(n) => out.push_str(&format!(" times {n}")),
            }
            if let Some(name) = name {
                out.push_str(&format!(" as {name}"));
            }
            if let Some(within) = within {
                out.push_str(&format!(" within {within}"));
            }
            out
        }
        Expectation::Response {
            exchange,
            within,
            checks,
        } => {
            let mut out = format!("response {exchange}");
            if let Some(within) = within {
                out.push_str(&format!(" within {within}"));
            }
            out.push_str(" { ");
            for check in checks {
                out.push_str(&print_expression(check));
                out.push_str("; ");
            }
            out + "}"
        }
        Expectation::That(condition) => format!("that {}", print_expression(condition)),
    }
}

fn print_pattern(pattern: &DeliveryPattern) -> String {
    let mut out = format!("{} -> {}", pattern.source, pattern.target);
    if let Some(message) = &pattern.message {
        out.push_str(&format!(": {}", quoted(message)));
    }
    if let Some(path) = &pattern.path {
        out.push_str(&format!(" {}", quoted(path)));
    }
    if let Some(condition) = &pattern.condition {
        out.push_str(&format!(" where {}", print_expression(condition)));
    }
    out
}

/// One invariant on one line, without documentation (also its source-map key).
pub fn invariant_text(invariant: &Invariant) -> String {
    match invariant {
        Invariant::Documented { invariant, .. } => invariant_text(invariant),
        Invariant::Always(condition) => format!("always {};", print_expression(condition)),
        Invariant::Response {
            trigger,
            response,
            within,
        } => format!(
            "response trigger: ({}), response: ({}), within: {within};",
            print_expression(trigger),
            print_expression(response)
        ),
        Invariant::Eventually { within, condition } => {
            format!(
                "eventually within {within}: ({});",
                print_expression(condition)
            )
        }
        Invariant::Scoped { scene, invariants } => {
            let inner: Vec<String> = invariants.iter().map(invariant_text).collect();
            format!(
                "scoped (scene: {}) {{ {} }}",
                quoted(scene),
                inner.join(" ")
            )
        }
    }
}
