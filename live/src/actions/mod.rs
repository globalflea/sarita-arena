// Copyright (c) 2026 the Sarita project authors

//! A scenario's `shell` and `http` actions in a live run. The run loop hands each action
//! over ([`ActionRunner::start`]) and goes on; a task of the live runtime carries it out and sends the result to
//! the run's inbox ([`Inbound::ActionDone`]), which the run records as `ACTION_DONE`. When the run ends, what still
//! runs is stopped ([`LiveActions::finish`]): a command's process group gets SIGTERM, then SIGKILL, a request is
//! dropped; every wait is bounded.

mod prepare;
mod shell;

#[cfg(feature = "http")]
mod http;

use std::path::Path;
use std::time::Duration;

use sarita_arena::run::{
    ActionOutcome, ActionResult, ActionRunner, Inbound, OutsideAction, OutsideRequest,
};
use sarita_arena::value::{Object, Value};
use tokio::runtime::Handle;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub(crate) use prepare::{Resolved, resolve_actions};

use crate::env::UutSpec;
use crate::interrupts::InterruptHandle;
use crate::runtime::LiveRuntime;

/// How long the end of a run waits for its actions to stop before it abandons them.
const FINISH_LIMIT: Duration = Duration::from_secs(6);

/// The actions of one live run: started on the live runtime, their results sent to the run's inbox.
pub(crate) struct LiveActions {
    handle: Handle,
    inbox: UnboundedSender<Inbound>,
    resolved: Resolved,
    uuts: Vec<UutSpec>,
    interrupts: Option<InterruptHandle>,
    stop: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
}

impl LiveActions {
    /// The actions of a run whose commands and URLs are `resolved`, against the real nodes `uuts`.
    pub(crate) fn new(
        runtime: &LiveRuntime,
        inbox: UnboundedSender<Inbound>,
        resolved: Resolved,
        uuts: Vec<UutSpec>,
    ) -> LiveActions {
        LiveActions {
            handle: runtime.handle(),
            inbox,
            resolved,
            uuts,
            interrupts: runtime.interrupts(),
            stop: watch::channel(false).0,
            tasks: Vec::new(),
        }
    }

    /// Stops what still runs (bounded: at most [`FINISH_LIMIT`], then the tasks are aborted) and forgets it.
    pub(crate) fn finish(&mut self, runtime: &LiveRuntime) {
        let tasks = std::mem::take(&mut self.tasks);
        if tasks.iter().all(JoinHandle::is_finished) {
            return;
        }
        let _ = self.stop.send(true);
        runtime.block_on(async {
            let aborts: Vec<_> = tasks.iter().map(JoinHandle::abort_handle).collect();
            let all = async {
                for task in tasks {
                    let _ = task.await;
                }
            };
            if tokio::time::timeout(FINISH_LIMIT, all).await.is_err() {
                aborts.iter().for_each(tokio::task::AbortHandle::abort);
            }
        });
    }

    fn text(&self, written: &str) -> String {
        self.resolved
            .0
            .get(written)
            .cloned()
            .unwrap_or_else(|| written.to_owned())
    }
}

impl ActionRunner for LiveActions {
    fn start(&mut self, action: OutsideAction) -> Result<(), String> {
        self.tasks.retain(|task| !task.is_finished());
        let micros = action.timeout.as_micros();
        let limit = Duration::from_micros(micros);
        let inbox = self.inbox.clone();
        let id = action.id;
        let began = tokio::time::Instant::now();
        let stops_itself = matches!(action.request, OutsideRequest::Shell { .. });
        let task: std::pin::Pin<Box<dyn Future<Output = ActionOutcome> + Send>> =
            match action.request {
                OutsideRequest::Shell { command } => {
                    let cwd = action.location.as_ref().and_then(|l| {
                        let folder = Path::new(&l.file).parent()?;
                        (!folder.as_os_str().is_empty()).then(|| folder.to_path_buf())
                    });
                    Box::pin(shell::run_shell(
                        self.text(&command),
                        cwd,
                        limit,
                        self.interrupts.clone(),
                        self.stop.subscribe(),
                    ))
                }
                OutsideRequest::Http {
                    method,
                    url,
                    headers,
                    body,
                } => self.http(method, url, headers, body, limit),
            };
        let stop = self.stop.subscribe();
        self.tasks.push(self.handle.spawn(async move {
            let mut stop = stop;
            // At the end of the run a command stops its own group (so its future must not be dropped), and a
            // request is dropped.
            let outcome = if stops_itself {
                task.await
            } else {
                tokio::select! {
                    outcome = task => outcome,
                    _ = stop.wait_for(|stopped| *stopped) => return,
                }
            };
            let took = u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
            let _ = inbox.send(Inbound::ActionDone(ActionResult {
                id,
                outcome,
                took_micros: took,
            }));
        }));
        Ok(())
    }
}

impl LiveActions {
    #[cfg(feature = "http")]
    fn http(
        &self,
        method: String,
        url: String,
        headers: std::collections::BTreeMap<String, String>,
        body: Value,
        limit: Duration,
    ) -> std::pin::Pin<Box<dyn Future<Output = ActionOutcome> + Send>> {
        let url = self.text(&url);
        let tls = self
            .uuts
            .iter()
            .find(|u| u.via.is_none() && !u.url.is_empty() && url.starts_with(&u.url))
            .and_then(|u| u.tls.clone());
        Box::pin(http::run_http(http::Call {
            method,
            url,
            headers,
            body,
            limit,
            tls,
        }))
    }

    /// Without HTTP an `http` action cannot be sent (such a scenario is refused before the run starts).
    #[cfg(not(feature = "http"))]
    fn http(
        &self,
        _method: String,
        _url: String,
        _headers: std::collections::BTreeMap<String, String>,
        _body: Value,
        _limit: Duration,
    ) -> std::pin::Pin<Box<dyn Future<Output = ActionOutcome> + Send>> {
        let _ = &self.uuts;
        Box::pin(std::future::ready(ActionOutcome::Failed(
            crate::LiveError::not_in_build("HTTP", "http"),
        )))
    }
}

/// Adds `took` (`00:00:00.012`) and `tookMs` to a result.
fn add_took(value: &mut Object, took: Duration) {
    let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
    let time = sarita_arena::VirtualTime::from_ticks(micros.saturating_mul(1_000));
    value.insert("took".into(), Value::String(time.clock_string()));
    let millis = i64::try_from(took.as_millis()).unwrap_or(i64::MAX);
    value.insert("tookMs".into(), Value::Integer(millis));
}
