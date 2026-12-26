// Copyright (c) 2026 the Sarita project authors

//! The JSON form of counterexample files, field for field as Swift's `JSONEncoder` writes `ArenaCounterexample`
//! (absent optionals omitted, keys sorted, Foundation's pretty layout), and its checked decoding.

use sarita_sim::{ChoiceEntry, ChoiceLog, Counterexample, Deviation, Failure, RngSnapshot};
use serde::{Deserialize, Serialize};

use super::{ArenaCounterexample, ExploreError, ExploreOptions};
use crate::VirtualTime;
use crate::lang::Duration;
use crate::report::{MessageChoice, MessageChoiceCause, swift_json};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileJson {
    version: u64,
    scenario_file: String,
    seed: u64,
    max_duration_micros: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assumed_loss: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    explore_ties: Option<bool>,
    changed_messages: Vec<ChoiceJson>,
    counterexample: CounterexampleJson,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChoiceJson {
    index: usize,
    cause: MessageChoiceCause,
    source: String,
    target: String,
    event_type: String,
    time: TimeJson,
    dropped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overtook: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CounterexampleJson {
    scenario: String,
    seed: u64,
    schedule: usize,
    deviations: Vec<DeviationJson>,
    log: LogJson,
    property: String,
    index: usize,
    time: TimeJson,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choice_index: Option<usize>,
    explanation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    likelihood: Option<f64>,
}

#[derive(Serialize, Deserialize)]
struct DeviationJson {
    index: usize,
    point: sarita_sim::ChoicePoint,
    outcome: usize,
    natural: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    probability: Option<f64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogJson {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seed: Option<u64>,
    initial_state: RngSnapshot,
    entries: Vec<ChoiceEntry>,
}

#[derive(Serialize, Deserialize)]
struct TimeJson {
    microseconds: i64,
}

impl TimeJson {
    fn of(time: VirtualTime) -> TimeJson {
        TimeJson {
            microseconds: i64::try_from(time.as_micros()).unwrap_or(i64::MAX),
        }
    }

    /// Times in a file are virtual times of a run: refused when negative or beyond the duration bound.
    fn time(&self, field: &str) -> Result<VirtualTime, ExploreError> {
        micros(self.microseconds, field)
    }
}

fn micros(value: i64, field: &str) -> Result<VirtualTime, ExploreError> {
    u64::try_from(value)
        .ok()
        .filter(|&m| m <= Duration::MAX_MICROS)
        .map(|m| VirtualTime::from_ticks(m.saturating_mul(1_000)))
        .ok_or_else(|| invalid(format!("{field} {value} is not a time of a run")))
}

fn invalid(detail: String) -> ExploreError {
    ExploreError::InvalidFile(detail)
}

impl ArenaCounterexample {
    /// The file's JSON text, as the Swift tool writes it (sorted keys, Foundation's pretty layout, no trailing
    /// newline).
    pub fn encoded(&self) -> String {
        let cx = &self.counterexample;
        let file = FileJson {
            version: Self::CURRENT_VERSION,
            scenario_file: self.scenario_file.clone(),
            seed: self.options.seed,
            max_duration_micros: i64::try_from(self.options.max_duration.as_micros())
                .unwrap_or(i64::MAX),
            assumed_loss: self.options.assumed_loss,
            explore_ties: self.options.explore_ties.then_some(true),
            changed_messages: self.changed_messages.iter().map(choice_json).collect(),
            counterexample: CounterexampleJson {
                scenario: self.scenario_name.clone(),
                seed: cx.seed,
                schedule: cx.schedule,
                deviations: cx.deviations.iter().map(deviation_json).collect(),
                log: LogJson {
                    version: cx.log.version,
                    seed: cx.log.seed,
                    initial_state: cx.log.initial_state,
                    entries: cx.log.entries.clone(),
                },
                property: cx.failure.property.clone(),
                index: self.witness_index,
                time: TimeJson::of(self.time()),
                choice_index: Some(cx.log.entries.len()),
                explanation: cx.failure.description.clone(),
                likelihood: cx.likelihood(),
            },
        };
        serde_json::to_value(&file).map_or_else(|_| String::new(), |v| swift_json::pretty(&v))
    }

    /// Reads a counterexample file written by either tool. Refuses another format version, another choice-log
    /// version, a duration or time outside what a run can have, and a loss probability outside `[0, 1]`.
    pub fn decoded(text: &str) -> Result<ArenaCounterexample, ExploreError> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
        if !value.is_object() {
            return Err(invalid("not a JSON object".to_owned()));
        }
        if let Some(version) = value.get("version").and_then(serde_json::Value::as_u64)
            && version != Self::CURRENT_VERSION
        {
            return Err(ExploreError::UnsupportedFileVersion(version));
        }
        let file: FileJson = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
        if file.version != Self::CURRENT_VERSION {
            return Err(ExploreError::UnsupportedFileVersion(file.version));
        }
        let body = file.counterexample;
        if body.log.version != ChoiceLog::CURRENT_VERSION {
            return Err(invalid(format!(
                "choice log version {} is not supported (expected {})",
                body.log.version,
                ChoiceLog::CURRENT_VERSION
            )));
        }
        if let Some(p) = file.assumed_loss
            && !(0.0..=1.0).contains(&p)
        {
            return Err(ExploreError::InvalidProbability(p));
        }
        let options = ExploreOptions {
            seed: file.seed,
            max_duration: micros(file.max_duration_micros, "maxDurationMicros")?,
            assumed_loss: file.assumed_loss,
            explore_ties: file.explore_ties.unwrap_or(false),
        };
        let changed_messages = file
            .changed_messages
            .into_iter()
            .map(|c| {
                Ok(MessageChoice {
                    index: c.index,
                    cause: c.cause,
                    source: c.source,
                    target: c.target,
                    event_type: c.event_type,
                    time: c.time.time("changedMessages time")?,
                    dropped: c.dropped,
                    overtook: c.overtook,
                })
            })
            .collect::<Result<Vec<_>, ExploreError>>()?;
        let time = body.time.time("counterexample time")?;
        let mut log = ChoiceLog::new(body.log.seed, body.log.initial_state);
        log.entries = body.log.entries;
        let counterexample = Counterexample {
            seed: body.seed,
            schedule: body.schedule,
            deviations: body.deviations.into_iter().map(deviation).collect(),
            log,
            failure: Failure::new(body.property, body.explanation).at(time),
            minimal: false,
        };
        Ok(ArenaCounterexample {
            scenario_file: file.scenario_file,
            scenario_name: body.scenario,
            options,
            changed_messages,
            counterexample,
            witness_index: body.index,
        })
    }
}

fn choice_json(choice: &MessageChoice) -> ChoiceJson {
    ChoiceJson {
        index: choice.index,
        cause: choice.cause,
        source: choice.source.clone(),
        target: choice.target.clone(),
        event_type: choice.event_type.clone(),
        time: TimeJson::of(choice.time),
        dropped: choice.dropped,
        overtook: choice.overtook.clone(),
    }
}

fn deviation_json(d: &Deviation) -> DeviationJson {
    DeviationJson {
        index: d.index,
        point: d.point.clone(),
        outcome: d.outcome,
        natural: d.natural,
        probability: d.probability,
    }
}

fn deviation(d: DeviationJson) -> Deviation {
    Deviation {
        index: d.index,
        point: d.point,
        outcome: d.outcome,
        natural: d.natural,
        probability: d.probability,
    }
}
