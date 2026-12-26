// Copyright (c) 2026 the Sarita project authors

//! Readiness of a real node whose process Arena starts after the adapter's `Ready`:
//! the transport sends `AwaitNode`, the reader matches the adapter's `Reachable` or `Failed` by id. Only an adapter
//! that declared `AWAIT` is asked; for any other, such a node counts as ready once its process started, and the run
//! says so once per adapter. A node with `reset: true` is then reset (`Reset` with the same id, answered `ResetDone`
//! or `Failed`) before the answer is given, so it is reset once it is ready, as an HTTP `reset` follows `ready` (a
//! failed reset is reported as the built-in one is: `reset of Line failed: …`).

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::run::Inbound;
use tokio::sync::{mpsc, oneshot};

use super::AdapterTransport;
use super::proto::{self, from_arena};
use crate::bridge::Awaited;

/// A question for the reader: its id, where the answer goes, the node to reset once it is reachable (if any), and
/// whether that reset was already sent (the adapter is not asked `AwaitNode` then).
pub(crate) struct Waiter {
    id: u64,
    answer: oneshot::Sender<Awaited>,
    reset: Option<String>,
    resetting: Option<Awaited>,
}

/// The transport's share: whether the adapter can be asked, which nodes it resets after they are reachable, and
/// where the reader learns of new questions.
#[derive(Debug)]
pub(crate) struct Asking {
    /// The adapter declared `AWAIT`.
    pub(crate) capable: bool,
    told: bool,
    next: u64,
    resets: BTreeSet<String>,
    waiters: mpsc::UnboundedSender<Waiter>,
}

impl Asking {
    /// Asking through `waiters` (the reader holds the other end), if `capable`; `resets` are reset once reachable.
    pub(crate) fn new(
        capable: bool,
        resets: BTreeSet<String>,
        waiters: mpsc::UnboundedSender<Waiter>,
    ) -> Asking {
        Asking {
            capable,
            told: false,
            next: 0,
            resets,
            waiters,
        }
    }
}

impl AdapterTransport {
    /// Sends `AwaitNode` for `node`, or answers at once: `NotAsked` without `AWAIT` (said once), `Failed` when the
    /// session is down. A node to reset is reset first (also without `AWAIT`).
    pub(super) fn ask(&mut self, node: &str, answer: oneshot::Sender<Awaited>) {
        let reset = self.asking.resets.contains(node).then(|| node.to_owned());
        if !self.asking.capable {
            if !self.asking.told {
                self.asking.told = true;
                let line = format!(
                    "adapter {} did not declare AWAIT: {node} counts as ready once its process has started",
                    self.name
                );
                let _ = self.inbox.send(Inbound::Log {
                    source: self.name.clone(),
                    line,
                });
            }
            if reset.is_none() {
                let _ = answer.send(Awaited::NotAsked);
                return;
            }
        }
        if let Some(reason) = self.down() {
            let _ = answer.send(Awaited::Failed(format!(
                "adapter {} is down: {reason}",
                self.name
            )));
            return;
        }
        self.asking.next = self.asking.next.saturating_add(1);
        let id = self.asking.next;
        let resetting = (!self.asking.capable).then_some(Awaited::NotAsked);
        let message = match &resetting {
            Some(_) => from_arena::Message::Reset(proto::Reset {
                id,
                node: node.to_owned(),
            }),
            None => from_arena::Message::AwaitNode(proto::AwaitNode {
                id,
                node: node.to_owned(),
            }),
        };
        let waiter = Waiter {
            id,
            answer,
            reset,
            resetting,
        };
        if let Err(refused) = self.asking.waiters.send(waiter) {
            let answer = refused.0.answer;
            let _ = answer.send(Awaited::Failed("the adapter session has ended".into()));
            return;
        }
        self.send(message);
    }
}

/// An open question, by id.
struct Open {
    answer: oneshot::Sender<Awaited>,
    reset: Option<String>,
    resetting: Option<Awaited>,
}

/// The reader's share: the questions still open.
pub(crate) struct Waiters {
    new: mpsc::UnboundedReceiver<Waiter>,
    open: BTreeMap<u64, Open>,
}

impl std::fmt::Debug for Waiters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Waiters({} open)", self.open.len())
    }
}

impl Waiters {
    /// Learning of questions from `new`.
    pub(crate) fn new(new: mpsc::UnboundedReceiver<Waiter>) -> Waiters {
        Waiters {
            new,
            open: BTreeMap::new(),
        }
    }

    fn take_new(&mut self) {
        while let Ok(waiter) = self.new.try_recv() {
            let open = Open {
                answer: waiter.answer,
                reset: waiter.reset,
                resetting: waiter.resetting,
            };
            self.open.insert(waiter.id, open);
        }
    }

    /// `Reachable` for `id`: answered, or (a node to reset) the `Reset` to send now. `None`: no such question.
    pub(crate) fn reachable(&mut self, id: u64) -> Option<Option<from_arena::Message>> {
        self.take_new();
        let open = self.open.get_mut(&id)?;
        if open.resetting.is_some() {
            return None;
        }
        if let Some(node) = open.reset.clone() {
            open.resetting = Some(Awaited::Reachable);
            return Some(Some(from_arena::Message::Reset(proto::Reset { id, node })));
        }
        let open = self.open.remove(&id)?;
        let _ = open.answer.send(Awaited::Reachable);
        Some(None)
    }

    /// `ResetDone` for `id`; false when no reset with that id is open.
    pub(crate) fn reset_done(&mut self, id: u64) -> bool {
        self.take_new();
        if !self.open.get(&id).is_some_and(|o| o.resetting.is_some()) {
            return false;
        }
        match self.open.remove(&id) {
            Some(Open {
                answer,
                resetting: Some(awaited),
                ..
            }) => {
                let _ = answer.send(awaited);
                true
            }
            _ => false,
        }
    }

    /// `Failed` for `id` with `reason`; false when there is no such question.
    pub(crate) fn failed(&mut self, id: u64, reason: String) -> bool {
        self.take_new();
        let Some(open) = self.open.remove(&id) else {
            return false;
        };
        let awaited = match open.resetting {
            Some(_) => Awaited::ResetFailed(reason),
            None => Awaited::Failed(reason),
        };
        let _ = open.answer.send(awaited);
        true
    }

    /// The session is down: every open question, and any asked meanwhile, is answered `Failed`.
    pub(crate) fn close(&mut self, why: &str) {
        self.new.close();
        self.take_new();
        for (_, open) in std::mem::take(&mut self.open) {
            let _ = open.answer.send(Awaited::Failed(why.to_owned()));
        }
    }
}
