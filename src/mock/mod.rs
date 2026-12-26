// Copyright (c) 2026 the Sarita project authors

//! Rule-driven mocks (guide chapter 11): each mock instance is a [`NodeBehaviour`] that runs its template's GRL
//! rules through Sarita Stream once per input (start, request, event, timer,
//! response).
//!
//! An instance owns its state, its facts and its random stream for one run; the plan's templates are only read.
//! The rule engine is called synchronously. Arena's functions do not touch the run: they append effects to a sink
//! owned by that one engine call (module `sink`), and the mock turns the effects into [`Effect`]s that the run loop
//! applies in order.

mod answer;
mod builtins;
mod engine;
mod functions;
mod input;
mod lend;
mod load;
mod machine;
mod machine_grl;
mod machine_source;
mod request;
mod script;
mod sink;
mod template;
pub mod values;

pub use answer::CLIENT_GAVE_UP;
pub use load::{MockInstance, MockLoadError, MockPlan, MockTemplate, RESERVED_FACTS, ScriptSpec};
pub use machine::{CompiledMachine, compile_machine};
/// What a JavaScript mock module exports.
pub use sarita_arena_js::ScriptExports;
/// The values of GRL facts, and a template's compiled rules.
pub use sarita_stream::{engine::KnowledgeBase, model::FactValue};
pub use sink::{MAX_DELAY_MS, is_valid_delay, millis, stream_generator};

use std::cell::{RefCell, RefMut};
use std::collections::BTreeMap;
use std::rc::Rc;

use sarita_arena_js::ScriptModule;
use sarita_sim::Xoshiro256StarStar;

use crate::run::{Effect, Input, NodeBehaviour, NodeContext};
use crate::value::{Object, Value};
use input::MockInput;
use sink::MockEffect;
use values::fact;

/// The engine's cycle limit for one input; a mock whose rules do not finish within it fails that input.
pub const MAX_CYCLES: usize = 5000;

/// One mock instance in one run.
#[derive(Debug)]
pub struct MockNode<'p> {
    name: String,
    index: u64,
    template: &'p MockTemplate,
    state: String,
    facts: BTreeMap<String, FactValue>,
    prng: Xoshiro256StarStar,
    /// The template's JavaScript module in this run, shared with the template's other instances.
    script: SharedScript,
}

/// The JavaScript module of one template in one run, shared by all of the template's instances as Swift shares it
/// (module-level variables are seen by every instance), loaded at the first input of any of them. Unlike Swift,
/// a module never outlives its run. Instances are called one at a time on the run's thread, so the
/// cell is only ever borrowed by the one engine call in progress.
#[derive(Debug, Default, Clone)]
pub struct SharedScript(Rc<RefCell<Option<ScriptModule>>>);

impl SharedScript {
    /// The module's slot for one engine call (`None` while another call holds it, which a synchronous run never
    /// does).
    fn slot(&self) -> Option<RefMut<'_, Option<ScriptModule>>> {
        self.0.try_borrow_mut().ok()
    }
}

/// What one engine run produced.
struct Outcome {
    fired: Vec<String>,
    effects: Vec<MockEffect>,
}

impl<'p> MockNode<'p> {
    /// Instance `name` (number `index`) of `template`, for a run with `seed`: initial state, seed facts, the
    /// instance's own random stream (`mock:<name>`), and `script`, the template's module in this run (one
    /// [`SharedScript`] for all instances of a template).
    pub fn new(
        name: &str,
        index: u64,
        template: &'p MockTemplate,
        seed: u64,
        script: SharedScript,
    ) -> MockNode<'p> {
        MockNode {
            name: name.to_owned(),
            index,
            template,
            state: template.declaration.initial_state().to_owned(),
            facts: template
                .seed_facts
                .iter()
                .map(|(k, v)| (k.clone(), fact(v)))
                .collect(),
            prng: stream_generator(seed, &format!("mock:{name}")),
            script,
        }
    }

    /// The current state.
    pub fn state(&self) -> &str {
        &self.state
    }

    /// The facts kept between inputs, as values.
    pub fn facts(&self) -> Object {
        self.facts
            .iter()
            .map(|(k, v)| (k.clone(), values::value(v)))
            .collect()
    }

    /// Runs one input and returns its effects, in order: rules fired, a state change, then what the rules asked
    /// for; a request nobody answered gets the template's `unhandledStatus`.
    fn handle(&mut self, input: MockInput<'_>, at: &NodeContext<'_>) -> Vec<Effect> {
        let previous = self.state.clone();
        let unhandled_status = self.template.declaration.unhandled_status();
        let outcome = match self.run_engine(input, at) {
            Ok(outcome) => outcome,
            Err(message) => {
                let mut effects = vec![Effect::Fail(message)];
                if let Some(request) = input.request() {
                    effects.extend(answer::unanswered(
                        &self.state,
                        request,
                        "error",
                        unhandled_status,
                    ));
                }
                return effects;
            }
        };
        let mut effects: Vec<Effect> = outcome
            .fired
            .iter()
            .map(|rule| Effect::Fired {
                rule: rule.clone(),
                source: self.template.rule_sources.get(rule).cloned(),
            })
            .collect();
        if self.state != previous {
            effects.push(Effect::StateChanged {
                from: previous,
                to: self.state.clone(),
            });
        }
        let mut answered: Option<&'static str> = None;
        for effect in outcome.effects {
            effects.push(match effect {
                MockEffect::Respond {
                    status,
                    headers,
                    body,
                    delay_ms,
                } => match input.request() {
                    None => Effect::Fail(format!(
                        "Respond: the current input ({}) expects no reply",
                        input.fact_name()
                    )),
                    Some(request) if answered == Some("Respond") => Effect::Fail(format!(
                        "Respond: request #{} answered more than once",
                        request.exchange
                    )),
                    Some(request) if answered.is_some() => {
                        answer::twice(request, "Respond", answered.unwrap_or_default())
                    }
                    Some(_) => {
                        answered = Some("Respond");
                        Effect::Respond {
                            status,
                            headers,
                            body,
                            delay: millis(delay_ms),
                        }
                    }
                },
                MockEffect::Withhold { close } => {
                    answer::withhold(input.request(), input.fact_name(), &mut answered, close)
                }
                MockEffect::Send {
                    target,
                    event_type,
                    payload,
                    delay_ms,
                } => Effect::Send {
                    target,
                    event_type,
                    payload,
                    delay: millis(delay_ms),
                },
                MockEffect::Request(asked) => asked.into_effect(),
                MockEffect::StartTimer { name, delay_ms } => Effect::StartTimer {
                    name,
                    delay: millis(delay_ms),
                },
                MockEffect::CancelTimer(name) => Effect::CancelTimer(name),
                MockEffect::Arrive(barrier) => Effect::Arrive(barrier),
                MockEffect::Record {
                    event_type,
                    payload,
                } => Effect::Record {
                    event_type,
                    payload: payload.payload_text(),
                },
                MockEffect::Log(line) => Effect::Log(line),
                MockEffect::Invalid(message) => Effect::Fail(message),
                // Applied with the rest of the facts, after the run.
                MockEffect::SetFact { .. } => continue,
            });
        }
        match input.request() {
            Some(request) if answered.is_none() => {
                effects.extend(answer::unanswered(
                    &self.state,
                    request,
                    "unhandled",
                    unhandled_status,
                ));
            }
            // An answer no rule wanted is ignored: a request need not care about its answer.
            // So is the news that a client gave up waiting (a live run's `CLIENT_GAVE_UP`).
            _ if outcome.fired.is_empty()
                && !matches!(input, MockInput::Start | MockInput::Response { .. })
                && !matches!(input, MockInput::Event { event_type, .. } if event_type == CLIENT_GAVE_UP) =>
            {
                let summary = Object::from([
                    ("input".to_owned(), Value::from(input.fact_name())),
                    ("state".to_owned(), Value::from(self.state.as_str())),
                ]);
                effects.push(Effect::Unhandled(Value::Object(summary).canonical_json()));
            }
            _ => {}
        }
        effects
    }
}

impl NodeBehaviour for MockNode<'_> {
    fn kind(&self) -> &'static str {
        "mock"
    }

    fn start(&mut self, at: &NodeContext<'_>) -> Vec<Effect> {
        self.handle(MockInput::Start, at)
    }

    fn on_message(&mut self, input: Input<'_>, at: &NodeContext<'_>) -> Vec<Effect> {
        let input = match input {
            Input::Request(request) => MockInput::Request(request),
            Input::Event {
                event_type,
                source,
                payload,
            } => MockInput::Event {
                event_type,
                source,
                payload,
            },
            Input::Response {
                source,
                status,
                headers,
                body,
                tag,
            } => MockInput::Response {
                source,
                status,
                headers,
                body,
                tag,
            },
        };
        self.handle(input, at)
    }

    fn on_timer(&mut self, name: &str, at: &NodeContext<'_>) -> Vec<Effect> {
        self.handle(MockInput::Timer(name), at)
    }
}
