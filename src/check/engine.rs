// Copyright (c) 2026 the Sarita project authors

//! Verifying a formula over frames (Swift's `LTLEngine`): three-valued, with the witness frame of a violation.

use std::sync::Arc;

use sarita_sim::verification::{TemporalFormula, TraceEvaluator, TraceSample, Verdict, Witness};

use super::{LtlFormula, TraceView};
use crate::VirtualTime;
use crate::trace::Frame;

/// The three outcomes of checking a formula on a finite trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LtlVerdict {
    /// Holds (for ◻, W and ◻[≤d]: at least within the trace).
    Satisfied,
    /// Fails, whatever frames could follow.
    Violated,
    /// Depends on frames not recorded, such as a deadline after the end of the recording.
    Inconclusive,
}

/// The outcome of verifying one formula.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LtlReport {
    /// The name used in messages.
    pub rule_name: String,
    /// The formula, as text.
    pub formula: String,
    /// The verdict.
    pub verdict: LtlVerdict,
    /// For a violation: the position of the witness frame in the trace as given.
    pub violation_index: Option<usize>,
    /// For a violation: the witness frame's time.
    pub violation_time: Option<VirtualTime>,
    /// For a violation: the witness frame.
    pub violation_frame: Option<Frame>,
    /// For a violation: why.
    pub failure_explanation: Option<String>,
    /// For an inconclusive verdict: the obligation still open.
    pub pending_explanation: Option<String>,
}

impl LtlReport {
    /// Whether the verdict is [`LtlVerdict::Satisfied`].
    pub fn is_satisfied(&self) -> bool {
        self.verdict == LtlVerdict::Satisfied
    }

    /// Swift's one-line description: `✅ [PASSED] …`, `⏳ [PENDING] …` or `❌ [FAILED] …`.
    pub fn description(&self) -> String {
        match self.verdict {
            LtlVerdict::Satisfied => {
                format!("✅ [PASSED] Rule '{}': {}", self.rule_name, self.formula)
            }
            LtlVerdict::Inconclusive => format!(
                "⏳ [PENDING] Rule '{}': {}",
                self.rule_name,
                self.pending_explanation
                    .as_deref()
                    .unwrap_or("depends on frames not recorded")
            ),
            LtlVerdict::Violated => {
                let at = self
                    .violation_time
                    .map(|t| format!(" at {}", t.clock_string()))
                    .unwrap_or_default();
                let index = self
                    .violation_index
                    .map(|i| format!(" (frame #{i})"))
                    .unwrap_or_default();
                let reason = self
                    .failure_explanation
                    .as_ref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default();
                format!("❌ [FAILED] Rule '{}'{at}{index}{reason}", self.rule_name)
            }
        }
    }
}

/// Verifies `formula` over `frames` (see [`verify`]).
pub fn verify_frames(
    formula: &LtlFormula,
    frames: &[Frame],
    rule_name: &str,
    observed_until: Option<VirtualTime>,
) -> LtlReport {
    let view = Arc::new(TraceView::new(frames.to_vec()));
    let indexes: Vec<usize> = (0..frames.len()).collect();
    verify(formula, &view, &indexes, rule_name, observed_until)
}

/// Verifies `formula` over the frames of `view` at `indexes`, starting at the first of them. Frames are evaluated in
/// (time, sequence number) order; positions in the report refer to `indexes` as given. `observed_until`: every
/// frame recorded before this time is in the trace, so a deadline before it is observed; `None`: the last frame's
/// time. An empty trace is inconclusive.
pub fn verify(
    formula: &LtlFormula,
    view: &Arc<TraceView>,
    indexes: &[usize],
    rule_name: &str,
    observed_until: Option<VirtualTime>,
) -> LtlReport {
    let frames = view.frames();
    let key = |position: usize| {
        let frame = indexes.get(position).and_then(|&i| frames.get(i));
        (frame.map(|f| (f.timestamp, f.sequence_id)), position)
    };
    let mut order: Vec<usize> = (0..indexes.len()).collect();
    order.sort_by_key(|&position| key(position));
    let samples: Vec<TraceSample<usize>> = order
        .iter()
        .filter_map(|&position| {
            let index = *indexes.get(position)?;
            Some(TraceSample::new(frames.get(index)?.timestamp, index))
        })
        .collect();
    let evaluator = TraceEvaluator::new(observed_until);
    let temporal = formula.temporal(view);
    let mut report = LtlReport {
        rule_name: rule_name.to_owned(),
        formula: formula.to_string(),
        verdict: LtlVerdict::Satisfied,
        violation_index: None,
        violation_time: None,
        violation_frame: None,
        failure_explanation: None,
        pending_explanation: None,
    };
    match evaluator.evaluate(&temporal, &samples) {
        Ok(Verdict::Satisfied { .. }) => {}
        Ok(Verdict::Inconclusive { pending, .. }) => {
            report.verdict = LtlVerdict::Inconclusive;
            report.pending_explanation = Some(pending);
        }
        Ok(Verdict::Violated(witness)) => {
            let (sorted, explanation) =
                locate(formula, &temporal, &witness, &samples, &evaluator, view);
            let position = order.get(sorted).copied();
            let frame = position
                .and_then(|p| indexes.get(p))
                .and_then(|&i| frames.get(i));
            report.verdict = LtlVerdict::Violated;
            report.violation_index = position;
            report.violation_time = frame.map(|f| f.timestamp);
            report.violation_frame = frame.cloned();
            report.failure_explanation = Some(explanation);
        }
        // Unreachable: the samples are sorted by time above. Reported as open rather than trusted.
        Err(error) => {
            report.verdict = LtlVerdict::Inconclusive;
            report.pending_explanation = Some(error.to_string());
        }
    }
    report
}

/// The sample to report and why. For ◻φ: the first sample where φ definitely fails (for a response, the unanswered
/// trigger, with what was missing when the witness names the same sample); otherwise the evaluator's witness.
fn locate(
    formula: &LtlFormula,
    temporal: &TemporalFormula<usize>,
    witness: &Witness,
    samples: &[TraceSample<usize>],
    evaluator: &TraceEvaluator,
    view: &TraceView,
) -> (usize, String) {
    let event_type = |sample: usize| {
        samples
            .get(sample)
            .and_then(|s| view.frames().get(s.state))
            .map_or_else(String::new, |f| f.event_type.clone())
    };
    if let (LtlFormula::Globally(phi), TemporalFormula::Always(inner)) = (formula, temporal) {
        let first = evaluator
            .robustness(inner, samples)
            .ok()
            .and_then(|values| values.iter().position(|v| v.is_definitely_violated()));
        if let Some(j) = first {
            let failed = format!("Invariant '{phi}' failed at frame {j} ({})", event_type(j));
            if matches!(**phi, LtlFormula::Atom(_)) || witness.index != j {
                return (j, failed);
            }
            return (j, format!("{failed}: {}", witness.explanation));
        }
    }
    let k = if witness.index < samples.len() {
        witness.index
    } else {
        0
    };
    (
        k,
        format!(
            "Formula '{formula}' violated at frame {k} ({}): {}",
            event_type(k),
            witness.explanation
        ),
    )
}
