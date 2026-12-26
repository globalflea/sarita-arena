// Copyright (c) 2026 the Sarita project authors

//! The scenario's invariants over a recorded trace; scoped invariants are judged per scene visit.

use std::sync::Arc;

use super::{LtlFormula, LtlVerdict, Predicate, TraceView, verify};
use crate::VirtualTime;
use crate::lang::ast::Expr;
use crate::lang::{Invariant, SourceMap, SourcePath, invariant_text, print_expression};
use crate::report::{Failure, FailureKind};
use crate::trace::Frame;
use crate::value::{Value, decode_json};

/// What checking the invariants found: failures, and checks whose verdict depends on frames not recorded
/// (`⏳ PENDING` lines, such as a deadline after the end of the run), which are not failures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvariantResults {
    /// Violated invariants.
    pub failures: Vec<Failure>,
    /// Undecided checks.
    pub pending: Vec<String>,
}

impl InvariantResults {
    fn extend(&mut self, other: InvariantResults) {
        self.failures.extend(other.failures);
        self.pending.extend(other.pending);
    }
}

/// Checks `invariants` over every frame of `view`, observed until `end` (the run recorded every frame before it).
pub fn verify_invariants(
    invariants: &[Invariant],
    view: &Arc<TraceView>,
    source_map: &SourceMap,
    seed: u64,
    end: VirtualTime,
) -> InvariantResults {
    let checker = Checker {
        view,
        source_map,
        seed,
        end,
    };
    let all: Vec<usize> = (0..view.frames().len()).collect();
    let mut results = InvariantResults::default();
    for invariant in invariants {
        results.extend(checker.check(invariant, &all, end, None));
    }
    results
}

/// `Event.Data` and `Event.Delivery` of a frame. `Data` is the payload parsed as JSON, or the payload text as a
/// string when it is not JSON. For a `DELIVERED` frame (payload `{"from", "type", "payload", …}`), `Data` is the
/// delivered message's payload and `Delivery` the whole wrapper; on every other frame `Delivery` is null.
pub fn event_contents(frame: &Frame) -> (Value, Value) {
    let parsed = decode_json(frame.payload.as_bytes())
        .unwrap_or_else(|_| Value::String(frame.payload.clone()));
    if frame.event_type == "DELIVERED"
        && parsed.get("from").is_some()
        && parsed.get("type").is_some()
    {
        let data = parsed.get("payload").cloned().unwrap_or_default();
        return (data, parsed);
    }
    (parsed, Value::Null)
}

/// Where a scoped invariant is checked: one visit to a scene.
struct Scope {
    scene: String,
    /// `visit 2 of 3, 00:00:10.000 to 00:00:11.000`; `None` when the scene was visited once (or never).
    visit: Option<String>,
}

impl Scope {
    fn prefix(&self) -> String {
        let visit = self
            .visit
            .as_ref()
            .map(|v| format!(" ({v})"))
            .unwrap_or_default();
        format!("in scene '{}'{visit}: ", self.scene)
    }
}

struct Checker<'a> {
    view: &'a Arc<TraceView>,
    source_map: &'a SourceMap,
    seed: u64,
    end: VirtualTime,
}

impl Checker<'_> {
    fn check(
        &self,
        invariant: &Invariant,
        trace: &[usize],
        observed_until: VirtualTime,
        scope: Option<&Scope>,
    ) -> InvariantResults {
        let documentation = invariant.documentation().map(str::to_owned);
        let invariant = invariant.undocumented();
        let name = invariant_text(invariant);
        let location = self
            .source_map
            .get(&SourcePath::Invariant(name.clone()))
            .cloned();
        let prefix = scope.map(Scope::prefix).unwrap_or_default();
        let scene = scope.map(|s| s.scene.clone());
        let formula = match invariant {
            // `undocumented` never gives one; checked as the invariant it holds.
            Invariant::Documented { invariant, .. } => {
                return self.check(invariant, trace, observed_until, scope);
            }
            Invariant::Always(expr) => {
                LtlFormula::Globally(Box::new(LtlFormula::Atom(predicate(expr))))
            }
            Invariant::Response {
                trigger,
                response,
                within,
            } => LtlFormula::response(
                predicate(trigger),
                predicate(response),
                Some(within.to_virtual_time()),
            ),
            Invariant::Eventually { within, condition } => {
                let within = within.to_virtual_time();
                // A liveness property is never met by an empty trace: once its deadline was observed with nothing
                // recorded it fails; if observation ended before the deadline it is pending.
                if trace.is_empty() {
                    if within >= observed_until {
                        let line = format!(
                            "⏳ [PENDING] Rule '{prefix}{name}': no telemetry was recorded, and observation ended at {}, before the {} deadline",
                            observed_until.clock_string(),
                            within.clock_string()
                        );
                        return InvariantResults {
                            failures: Vec::new(),
                            pending: vec![line],
                        };
                    }
                    let message = format!(
                        "{prefix}{name} failed: no telemetry was recorded within {}",
                        within.clock_string()
                    );
                    let failure = Failure {
                        location,
                        scene,
                        documentation,
                        ..Failure::new(FailureKind::Invariant, message, self.end, self.seed)
                    };
                    return InvariantResults {
                        failures: vec![failure],
                        pending: Vec::new(),
                    };
                }
                LtlFormula::EventuallyWithin(
                    within,
                    Box::new(LtlFormula::Atom(predicate(condition))),
                )
            }
            Invariant::Scoped { scene, invariants } => {
                // Each visit is its own trace, observed until the scene was left (or the run ended).
                let visits = visits(self.view.frames(), scene, trace, observed_until);
                let count = visits.len();
                let mut results = InvariantResults::default();
                for member in invariants {
                    for (number, visit) in visits.iter().enumerate() {
                        let label = (count > 1).then(|| {
                            format!(
                                "visit {} of {count}, {} to {}",
                                number.saturating_add(1),
                                visit.start.clock_string(),
                                visit.end.clock_string()
                            )
                        });
                        let scope = Scope {
                            scene: scene.clone(),
                            visit: label,
                        };
                        results.extend(self.check(member, &visit.frames, visit.end, Some(&scope)));
                    }
                }
                return results;
            }
        };
        let report = verify(&formula, self.view, trace, &name, Some(observed_until));
        match report.verdict {
            LtlVerdict::Satisfied => InvariantResults::default(),
            LtlVerdict::Inconclusive => InvariantResults {
                failures: Vec::new(),
                pending: vec![format!("{prefix}{}", report.description())],
            },
            LtlVerdict::Violated => {
                let frame = report.violation_frame.as_ref();
                let failure = Failure {
                    location,
                    scene,
                    documentation,
                    expected: Some(name.clone()),
                    actual: frame.map(|f| {
                        format!(
                            "frame #{} {} {} {}",
                            f.sequence_id, f.source_node, f.event_type, f.payload
                        )
                    }),
                    frames: frame.map(|f| vec![f.sequence_id]).unwrap_or_default(),
                    ..Failure::new(
                        FailureKind::Invariant,
                        format!("{prefix}{}", report.description()),
                        report.violation_time.unwrap_or(self.end),
                        self.seed,
                    )
                };
                InvariantResults {
                    failures: vec![failure],
                    pending: Vec::new(),
                }
            }
        }
    }
}

fn predicate(expr: &Expr) -> Predicate {
    Predicate::expression(print_expression(expr), expr.clone())
}

/// One contiguous stay in a scene: its frames (its `SCENE_CHANGE` frame included), when it began and ended.
struct Visit {
    frames: Vec<usize>,
    start: VirtualTime,
    end: VirtualTime,
}

/// The visits to `scene` among the frames at `trace`, in order. A visit ends at the `SCENE_CHANGE` that leaves the
/// scene, or at `run_end`. A scene never entered is one empty visit up to `run_end`.
fn visits(frames: &[Frame], scene: &str, trace: &[usize], run_end: VirtualTime) -> Vec<Visit> {
    let mut current = "Init";
    let mut result = Vec::new();
    let mut open = (scene == current).then(|| Visit {
        frames: Vec::new(),
        start: VirtualTime::ZERO,
        end: run_end,
    });
    for &index in trace {
        let Some(frame) = frames.get(index) else {
            continue;
        };
        if frame.event_type == "SCENE_CHANGE" && frame.source_node == "Arena" {
            if current == scene && frame.payload != scene {
                if let Some(mut visit) = open.take() {
                    visit.end = frame.timestamp;
                    result.push(visit);
                }
            } else if current != scene && frame.payload == scene {
                open = Some(Visit {
                    frames: Vec::new(),
                    start: frame.timestamp,
                    end: run_end,
                });
            }
            current = &frame.payload;
        }
        if let Some(visit) = open.as_mut().filter(|_| current == scene) {
            visit.frames.push(index);
        }
    }
    result.extend(open);
    // "Init" left at its first instant is a visit with nothing in it; it only counts if it is the only one.
    let has_real_visit = result
        .iter()
        .any(|v| !(v.frames.is_empty() && v.start == v.end));
    if has_real_visit {
        result.retain(|v| !(v.frames.is_empty() && v.start == v.end));
        return result;
    }
    if result.is_empty() {
        return vec![Visit {
            frames: Vec::new(),
            start: run_end,
            end: run_end,
        }];
    }
    result
}
