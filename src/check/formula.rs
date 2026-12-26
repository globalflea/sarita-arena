// Copyright (c) 2026 the Sarita project authors

//! Temporal formulas over trace frames, written as Swift's `LTLFormula` writes them.

use std::fmt;
use std::sync::Arc;

use sarita_sim::verification::{SimProperty, TemporalFormula};

use super::TraceView;
use crate::VirtualTime;
use crate::lang::ast::Expr;
use crate::trace::Frame;
use crate::value::Object;

type Test = dyn Fn(&Frame, &Object) -> bool + Send + Sync;

/// A yes/no property of one frame, with a name used in messages. It sees the frame and the frame's evaluation
/// context (see [`TraceView`]).
#[derive(Clone)]
pub struct Predicate {
    name: String,
    test: Arc<Test>,
}

impl Predicate {
    /// A predicate named `name` testing frames.
    pub fn new(
        name: impl Into<String>,
        test: impl Fn(&Frame) -> bool + Send + Sync + 'static,
    ) -> Predicate {
        Predicate {
            name: name.into(),
            test: Arc::new(move |frame, _| test(frame)),
        }
    }

    /// An expression evaluated in each frame's context; anything but `true` (`null` included) does not hold.
    pub fn expression(name: impl Into<String>, expr: Expr) -> Predicate {
        Predicate {
            name: name.into(),
            test: Arc::new(move |_, context| crate::expr::holds(&expr, context)),
        }
    }

    /// `eventType == '<type>'`.
    pub fn event_type(event_type: &str) -> Predicate {
        let wanted = event_type.to_owned();
        Predicate::new(format!("eventType == '{event_type}'"), move |frame| {
            frame.event_type == wanted
        })
    }

    /// The predicate's name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Debug for Predicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// A linear temporal formula over frames, with optional time bounds.
#[derive(Debug, Clone)]
pub enum LtlFormula {
    /// A frame predicate.
    Atom(Predicate),
    /// ¬φ
    Not(Box<LtlFormula>),
    /// φ ∧ ψ
    And(Box<LtlFormula>, Box<LtlFormula>),
    /// φ ∨ ψ
    Or(Box<LtlFormula>, Box<LtlFormula>),
    /// φ → ψ
    Implies(Box<LtlFormula>, Box<LtlFormula>),
    /// ◯φ: holds at the next frame.
    Next(Box<LtlFormula>),
    /// ◻φ: holds at every frame from here on.
    Globally(Box<LtlFormula>),
    /// ◇φ: holds at some frame from here on.
    Finally(Box<LtlFormula>),
    /// φ U ψ
    Until(Box<LtlFormula>, Box<LtlFormula>),
    /// φ W ψ
    WeakUntil(Box<LtlFormula>, Box<LtlFormula>),
    /// ◇[≤ d]φ
    EventuallyWithin(VirtualTime, Box<LtlFormula>),
    /// ◻[≤ d]φ
    GloballyWithin(VirtualTime, Box<LtlFormula>),
}

impl LtlFormula {
    /// ◻ predicate.
    pub fn always(predicate: Predicate) -> LtlFormula {
        LtlFormula::Globally(Box::new(LtlFormula::Atom(predicate)))
    }

    /// ◇ predicate.
    pub fn eventually(predicate: Predicate) -> LtlFormula {
        LtlFormula::Finally(Box::new(LtlFormula::Atom(predicate)))
    }

    /// ◻(trigger → ◇[≤ within] response), or ◻(trigger → ◇ response) without a bound.
    pub fn response(
        trigger: Predicate,
        response: Predicate,
        within: Option<VirtualTime>,
    ) -> LtlFormula {
        let answer = LtlFormula::Atom(response);
        let answered = match within {
            Some(d) => LtlFormula::EventuallyWithin(d, Box::new(answer)),
            None => LtlFormula::Finally(Box::new(answer)),
        };
        LtlFormula::Globally(Box::new(LtlFormula::Implies(
            Box::new(LtlFormula::Atom(trigger)),
            Box::new(answered),
        )))
    }

    /// The formula for the kernel's evaluator; samples are frame indexes into `view`.
    pub(super) fn temporal(&self, view: &Arc<TraceView>) -> TemporalFormula<usize> {
        let both = |l: &LtlFormula, r: &LtlFormula| (l.temporal(view), r.temporal(view));
        match self {
            LtlFormula::Atom(predicate) => {
                let view = Arc::clone(view);
                let test = Arc::clone(&predicate.test);
                TemporalFormula::atom(SimProperty::boolean(
                    predicate.name.clone(),
                    move |index: &usize| {
                        view.at(*index)
                            .is_some_and(|(frame, context)| test(frame, context))
                    },
                ))
            }
            LtlFormula::Not(f) => TemporalFormula::negated(f.temporal(view)),
            LtlFormula::And(l, r) => {
                let (l, r) = both(l, r);
                TemporalFormula::and(l, r)
            }
            LtlFormula::Or(l, r) => {
                let (l, r) = both(l, r);
                TemporalFormula::or(l, r)
            }
            LtlFormula::Implies(l, r) => {
                let (l, r) = both(l, r);
                TemporalFormula::implies(l, r)
            }
            LtlFormula::Next(f) => TemporalFormula::next(f.temporal(view)),
            LtlFormula::Globally(f) => TemporalFormula::always(f.temporal(view)),
            LtlFormula::Finally(f) => TemporalFormula::eventually(f.temporal(view)),
            LtlFormula::Until(l, r) => {
                let (l, r) = both(l, r);
                TemporalFormula::until(l, r)
            }
            LtlFormula::WeakUntil(l, r) => {
                let (l, r) = both(l, r);
                TemporalFormula::weak_until(l, r)
            }
            LtlFormula::EventuallyWithin(d, f) => {
                TemporalFormula::eventually_within(*d, f.temporal(view))
            }
            LtlFormula::GloballyWithin(d, f) => {
                TemporalFormula::always_within(*d, f.temporal(view))
            }
        }
    }
}

impl fmt::Display for LtlFormula {
    /// Swift's text: `◻((a → ◇[≤ 00:00:01.000](b)))`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LtlFormula::Atom(p) => f.write_str(&p.name),
            LtlFormula::Not(x) => write!(f, "¬({x})"),
            LtlFormula::And(l, r) => write!(f, "({l} ∧ {r})"),
            LtlFormula::Or(l, r) => write!(f, "({l} ∨ {r})"),
            LtlFormula::Implies(l, r) => write!(f, "({l} → {r})"),
            LtlFormula::Next(x) => write!(f, "◯({x})"),
            LtlFormula::Globally(x) => write!(f, "◻({x})"),
            LtlFormula::Finally(x) => write!(f, "◇({x})"),
            LtlFormula::Until(l, r) => write!(f, "({l} U {r})"),
            LtlFormula::WeakUntil(l, r) => write!(f, "({l} W {r})"),
            LtlFormula::EventuallyWithin(d, x) => write!(f, "◇[≤ {}]({x})", d.clock_string()),
            LtlFormula::GloballyWithin(d, x) => write!(f, "◻[≤ {}]({x})", d.clock_string()),
        }
    }
}
