// Copyright (c) 2026 the Sarita project authors

//! Checking a recorded trace: temporal formulas over frames (Swift's `LTLFormula` and `LTLEngine`, evaluated by
//! the kernel's three-valued [`TraceEvaluator`](sarita_sim::verification::TraceEvaluator)), and the
//! scenario's invariants, including scoped invariants judged per scene visit.

mod engine;
mod formula;
mod invariants;
mod view;

pub use engine::{LtlReport, LtlVerdict, verify, verify_frames};
pub use formula::{LtlFormula, Predicate};
pub use invariants::{InvariantResults, event_contents, verify_invariants};
pub use view::TraceView;
