// Copyright (c) 2026 the Sarita project authors

//! `shell` and `http` actions: the run loop hands the action to an [`ActionRunner`] and
//! goes on; the result comes back through the inbox ([`Inbound::ActionDone`](super::Inbound::ActionDone)), is
//! recorded as `ACTION_DONE` from the node that ran the rule, and becomes the action's named value at that instant.
//! Virtual runs have no runner ([`NoActions`]): a scenario with such actions is refused before it runs.

use std::collections::BTreeMap;

use super::engine::Engine;
use super::state::{ActionCtx, ActionPath};
use crate::VirtualTime;
use crate::lang::SourceLocation;
use crate::lang::ast::Action;
use crate::value::{Object, Value};

/// How many characters of a result the `ACTION_DONE` frame shows (`output` of a command, the body of an answer).
pub const FRAME_EXCERPT: usize = 200;

/// What an action asks for, as written (`${…}` not yet interpolated).
#[derive(Debug, Clone, PartialEq)]
pub enum OutsideRequest {
    /// `shell "command"`.
    Shell {
        /// The command.
        command: String,
    },
    /// `http METHOD "url" …`.
    Http {
        /// The method, in capitals.
        method: String,
        /// The URL.
        url: String,
        /// The headers.
        headers: BTreeMap<String, String>,
        /// The body (`null`: none).
        body: Value,
    },
}

/// One `shell` or `http` action to carry out.
#[derive(Debug, Clone, PartialEq)]
pub struct OutsideAction {
    /// Its number in the run, carried back by the result.
    pub id: u64,
    /// The name its result gets.
    pub name: String,
    /// What to do.
    pub request: OutsideRequest,
    /// Its time limit.
    pub timeout: VirtualTime,
    /// Where the action is written.
    pub location: Option<SourceLocation>,
}

/// How an action ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionOutcome {
    /// It finished: the named value (`exit`, `output`, `json` for a command; `status`, `headers`, `body` for a
    /// request; `took` and `tookMs` for both).
    Done(Object),
    /// It was still running at its limit and was stopped (its process group ended).
    Overrun,
    /// It could not be started (or the request could not be sent): why.
    Failed(String),
}

/// The result of action `id`, and how long it took (microseconds).
#[derive(Debug, Clone, PartialEq)]
pub struct ActionResult {
    /// The action's number ([`OutsideAction::id`]).
    pub id: u64,
    /// How it ended.
    pub outcome: ActionOutcome,
    /// How long it ran.
    pub took_micros: u64,
}

/// What carries out `shell` and `http` actions. `start` must not wait for the action: the result comes back
/// through the run's inbox.
pub trait ActionRunner {
    /// Starts `action`; an error when it cannot even be handed over.
    fn start(&mut self, action: OutsideAction) -> Result<(), String>;
}

/// A runner lent to a run ([`Runner::with_action_runner`](super::Runner::with_action_runner) with `&mut runner`):
/// the caller keeps it, to end what still runs after the run.
impl<T: ActionRunner + ?Sized> ActionRunner for &mut T {
    fn start(&mut self, action: OutsideAction) -> Result<(), String> {
        (**self).start(action)
    }
}

/// Virtual runs: no action can run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoActions;

impl ActionRunner for NoActions {
    fn start(&mut self, _action: OutsideAction) -> Result<(), String> {
        Err("shell and http actions run only in a live run (run --env)".into())
    }
}

/// An action that has started and not yet ended.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Running {
    pub(super) name: String,
    pub(super) word: &'static str,
    pub(super) ctx: ActionCtx,
    pub(super) path: ActionPath,
    pub(super) timeout: VirtualTime,
}

impl Engine<'_, '_> {
    /// Hands a `shell` or `http` action to the runner (frame `ACTION_STARTED` from the actor).
    pub(super) fn start_outside(&mut self, action: &Action, ctx: &ActionCtx, path: &ActionPath) {
        let (word, name, timeout, request) = match action {
            Action::Shell(shell) => (
                "shell",
                &shell.name,
                shell.timeout,
                OutsideRequest::Shell {
                    command: shell.command.clone(),
                },
            ),
            Action::Http(http) => {
                if let Some(payload) = &http.payload
                    && self.payload_missing(payload, "http", ctx, path)
                {
                    return;
                }
                let body = http.payload.as_ref().map_or(Value::Null, |p| {
                    crate::expr::evaluate(p, &self.context(ctx))
                });
                let request = OutsideRequest::Http {
                    method: http.method.clone(),
                    url: http.url.clone(),
                    headers: http.headers.clone().unwrap_or_default(),
                    body,
                };
                ("http", &http.name, http.timeout, request)
            }
            _ => return,
        };
        self.st.next_outside = self.st.next_outside.saturating_add(1);
        let id = self.st.next_outside;
        let timeout = timeout.to_virtual_time();
        let started = Object::from([
            ("kind".to_owned(), Value::String(word.into())),
            ("name".to_owned(), Value::String(name.clone())),
            ("timeout".to_owned(), Value::String(timeout.clock_string())),
        ]);
        self.st.record(
            &ctx.actor,
            "ACTION_STARTED",
            Value::Object(started).canonical_json(),
        );
        self.st.named.started.insert(name.clone());
        let location = self.location(&self.action_source(path));
        let handed = self.ext.actions.start(OutsideAction {
            id,
            name: name.clone(),
            request,
            timeout,
            location,
        });
        if let Err(error) = handed {
            let message = format!("{word} action '{name}' could not be started: {error}");
            let actor = ctx.actor.clone();
            self.runtime_failure(
                message.clone(),
                &actor,
                "LIVE_ERROR",
                message,
                ctx,
                Some(path),
            );
            self.st
                .named
                .ended
                .insert(name.clone(), "could not be started".into());
            return;
        }
        let running = Running {
            name: name.clone(),
            word,
            ctx: ctx.clone(),
            path: path.clone(),
            timeout,
        };
        self.st.outside.insert(id, running);
    }
}
