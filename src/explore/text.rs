// Copyright (c) 2026 the Sarita project authors

//! The text of exploration output: C `printf` number forms Swift's `String(format:)` uses, paths shown relative to
//! the working directory, and the coverage sentences.

use sarita_sim::{ChoiceKind, Deviation, ExplorationStrategy, StopReason};

/// `value` as C's `%.<precision>e` writes it: `1.0e-04` (the exponent has a sign and at least two digits).
pub fn c_exponent(value: f64, precision: usize) -> String {
    if !value.is_finite() {
        return non_finite(value);
    }
    let text = format!("{value:.precision$e}");
    match text.split_once('e') {
        Some((mantissa, exponent)) => format!("{mantissa}e{}", c_exponent_digits(exponent)),
        None => text,
    }
}

/// `value` as C's `%g` writes it: six significant digits, trailing zeros removed, exponent form below 10^-4 and
/// from 10^6 on (`0.01`, `1e-05`, `0.5`, `1`).
pub fn c_general(value: f64) -> String {
    if !value.is_finite() {
        return non_finite(value);
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    let scientific = format!("{value:.5e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-4..6).contains(&exponent) {
        return format!(
            "{}e{}",
            strip_zeros(mantissa),
            c_exponent_digits(&exponent.to_string())
        );
    }
    let decimals = usize::try_from(5_i32.saturating_sub(exponent)).unwrap_or(0);
    strip_zeros(&format!("{value:.decimals$}")).to_owned()
}

fn c_exponent_digits(exponent: &str) -> String {
    let (sign, digits) = match exponent.strip_prefix('-') {
        Some(digits) => ('-', digits),
        None => ('+', exponent.trim_start_matches('+')),
    };
    format!("{sign}{digits:0>2}")
}

fn strip_zeros(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

fn non_finite(value: f64) -> String {
    if value.is_nan() {
        "nan".to_owned()
    } else if value > 0.0 {
        "inf".to_owned()
    } else {
        "-inf".to_owned()
    }
}

/// `line` with every absolute path under `directory` shown relative to it, for printing only (saved
/// counterexamples keep absolute paths). A `directory` of `/` changes nothing.
pub fn relative_paths(line: &str, directory: &str) -> String {
    let prefix = if directory.ends_with('/') {
        directory.to_owned()
    } else {
        format!("{directory}/")
    };
    if prefix == "/" {
        line.to_owned()
    } else {
        line.replace(&prefix, "")
    }
}

/// What a deviation changed: `lost`, `delivered (naturally lost)` or `reordered`.
pub(super) fn verb(deviation: &Deviation) -> &'static str {
    if deviation.point.kind == ChoiceKind::TieBreak {
        "reordered"
    } else if deviation.outcome == 1 {
        "lost"
    } else {
        "delivered (naturally lost)"
    }
}

/// The claim a complete search makes, in the scenario's terms.
pub(super) fn arena_coverage(strategy: &ExplorationStrategy, ties: bool) -> String {
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    match strategy {
        ExplorationStrategy::DeviationBounded {
            max_deviations: k,
            max_choice_index: n,
        } => {
            if ties {
                format!(
                    "every run with ≤ {k} lost or reordered message{} among the first {n} choices",
                    plural(*k)
                )
            } else {
                format!(
                    "every run with ≤ {k} lost message{} among the first {n} message choices",
                    plural(*k)
                )
            }
        }
        ExplorationStrategy::Exhaustive {
            max_choice_index: n,
        } => {
            if ties {
                format!("every combination of losses and orders among the first {n} choices")
            } else {
                format!("every combination of losses among the first {n} message choices")
            }
        }
        ExplorationStrategy::Random {
            runs,
            flip_probability,
            ..
        } => format!("{runs} random runs (flip probability {flip_probability})"),
    }
}

/// The search's own claim and why it stopped, worded as Swift's `ScheduleExplorer` words it (Sarita Sim adds
/// ", extensions of failing schedules not run" and words a stop request differently).
pub(super) fn search_coverage(
    strategy: &ExplorationStrategy,
    stop: &StopReason,
    runs: usize,
) -> String {
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    let base = match strategy {
        ExplorationStrategy::DeviationBounded {
            max_deviations: k,
            max_choice_index: n,
        } => format!(
            "every schedule with ≤ {k} deviation{} at choice indices < {n}",
            plural(*k)
        ),
        ExplorationStrategy::Exhaustive {
            max_choice_index: n,
        } => {
            format!("every schedule over the first {n} choices")
        }
        ExplorationStrategy::Random {
            runs,
            flip_probability,
            seeds,
        } => {
            let seeds = seeds
                .as_ref()
                .map_or(String::new(), |s| format!(", {} seeds", s.len()));
            format!("{runs} random runs (flip probability {flip_probability}{seeds})")
        }
    };
    match stop {
        StopReason::Finished => base,
        StopReason::Counterexample { schedule } => {
            format!("{base}, stopped at the first counterexample (schedule {schedule})")
        }
        StopReason::MaxRuns(max) => format!("{base}, not complete: maxRuns {max} reached"),
        StopReason::StopRequested => {
            format!("{base}, not complete: time limit reached after {runs} runs")
        }
    }
}
