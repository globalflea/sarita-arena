// Copyright (c) 2026 the Sarita project authors

//! HTTP as a transport: the mock and proxy listeners (requests from outside, each parked until its mock answers)
//! and Arena's client for real nodes (a scenario's requests, proxied requests passed on upstream, a mock's `Send` as
//! `POST <events path>`). Requests to real nodes go out concurrently, on tasks of the dispatcher's set. A node with a
//! `tls { }` block (a `uut`, or a proxied node through its proxy's `ca`) gets a client of its own; a failed TLS
//! handshake with a node is also a `LIVE_ERROR` from it, once per cause.

use std::collections::BTreeMap;
use std::net::TcpListener as StdListener;

use sarita_arena::run::Message;
use tokio::sync::mpsc::UnboundedSender;

use super::{BoxFuture, Outlet, Transport};
use crate::body::TraceContext;
use crate::bridge::{Command, HttpAnswer, MockReply, Reply};
use crate::env::{ListenerSpec, LivePlan};
use crate::listener::{Listener, Shared};
use crate::{LiveError, http_out};

/// The HTTP share of one run.
pub(crate) struct HttpTransport {
    listeners: Vec<Listener>,
    client: reqwest::Client,
    /// The clients of nodes with their own TLS settings.
    clients: BTreeMap<String, reqwest::Client>,
    shared: Shared,
    base_urls: BTreeMap<String, String>,
    event_paths: BTreeMap<String, String>,
    trace: TraceContext,
}

impl HttpTransport {
    /// Serves `sockets` (bound for `plan.listeners`, in order) and builds the client for the plan's real nodes.
    /// Must be called inside the live runtime. On an error, the listeners already serving are stopped.
    pub(crate) async fn start<F: FnMut(&str) + ?Sized>(
        plan: &LivePlan,
        sockets: Vec<StdListener>,
        commands: &UnboundedSender<Command>,
        seed: u64,
        say: &mut F,
    ) -> Result<HttpTransport, LiveError> {
        let mut listeners = Vec::new();
        let mut started = Ok(());
        let shared = Shared::default();
        for (spec, socket) in plan.listeners.iter().zip(sockets) {
            match Listener::start(spec, socket, commands.clone(), &shared) {
                Ok(listener) => listeners.push(listener),
                Err(e) => {
                    started = Err(LiveError::Listen(address(spec), e));
                    break;
                }
            }
            say(&format!(
                "   • Mock listener:   {} ({})",
                spec.base_url(),
                served(spec)
            ));
        }
        let clients = started.and_then(|()| clients(plan).map_err(LiveError::Runtime));
        let (client, clients) = match clients {
            Ok(clients) => clients,
            Err(error) => {
                for listener in listeners {
                    listener.stop().await;
                }
                return Err(error);
            }
        };
        Ok(HttpTransport {
            listeners,
            client,
            clients,
            shared,
            base_urls: plan.base_urls(),
            event_paths: plan
                .uuts
                .iter()
                .map(|u| (u.name.clone(), u.events_path.clone()))
                .collect(),
            trace: TraceContext::new(seed),
        })
    }
}

impl Transport for HttpTransport {
    fn hosts(&self, _node: &str) -> bool {
        // An HTTP mock's `Send` is a request to the real node it targets: carried because this transport reaches it.
        false
    }

    fn reaches(&self, node: &str) -> bool {
        self.base_urls.contains_key(node)
    }

    fn answers(&self, reply: &Reply) -> bool {
        matches!(reply, Reply::Http(_))
    }

    fn deliver<'a>(&'a mut self, message: Message, out: &'a mut Outlet) -> BoxFuture<'a, ()> {
        let Some(base) = self.base_urls.get(&message.target).cloned() else {
            let text = format!("no URL for real node {}", message.target);
            out.error(message.target, text);
            return Box::pin(async {});
        };
        let http = self
            .clients
            .get(&message.target)
            .unwrap_or(&self.client)
            .clone();
        let inbox = out.inbox.clone();
        if let Some(request) = message.request.clone() {
            let trace = self.trace.clone();
            let reported = self.shared.reported.clone();
            out.tasks.spawn(async move {
                let node = message.target.clone();
                let answer = http_out::perform(http, trace, base.clone(), message, request).await;
                if let Some(error) = tls_problem(&answer, &node, &base, &reported) {
                    let _ = inbox.send(error);
                }
                let _ = inbox.send(answer);
            });
        } else {
            let path = self
                .event_paths
                .get(&message.target)
                .map_or("/events", String::as_str);
            let url = format!("{base}{path}");
            let traceparent = self.trace.traceparent(out.next_exchange());
            out.tasks.spawn(async move {
                if let Some(problem) = http_out::post(http, traceparent, url, message).await {
                    let _ = inbox.send(problem);
                }
            });
        }
        Box::pin(async {})
    }

    fn reply<'a>(
        &'a mut self,
        reply: Reply,
        answer: MockReply,
        _: &'a mut Outlet,
    ) -> BoxFuture<'a, ()> {
        // The listener's handler is waiting on the other end; a client that gave up is no error.
        self.turn_away(reply, answer);
        Box::pin(async {})
    }

    fn turn_away(&mut self, reply: Reply, answer: MockReply) -> Option<Reply> {
        match reply {
            Reply::Http(waiter) => {
                let _ = waiter.answer.send(HttpAnswer::Reply(answer));
                None
            }
            #[cfg(feature = "mqtt")]
            other @ Reply::Mqtt(_) => Some(other),
            #[cfg(feature = "adapter")]
            other @ Reply::Adapter(_) => Some(other),
        }
    }

    fn close_request(&mut self, reply: Reply) -> Option<Reply> {
        match reply {
            Reply::Http(waiter) => {
                let _ = waiter.answer.send(HttpAnswer::Close);
                None
            }
            #[cfg(feature = "mqtt")]
            other @ Reply::Mqtt(_) => Some(other),
            #[cfg(feature = "adapter")]
            other @ Reply::Adapter(_) => Some(other),
        }
    }

    fn connected<'a>(&'a mut self, _node: &'a str, _up: bool) -> BoxFuture<'a, ()> {
        // A disconnected HTTP mock's requests are turned away by the dispatcher; the listener stays up.
        Box::pin(async {})
    }

    fn finish(&mut self) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async { Vec::new() })
    }

    fn close(&mut self) -> BoxFuture<'_, ()> {
        let listeners = std::mem::take(&mut self.listeners);
        Box::pin(async move {
            for listener in listeners {
                listener.stop().await;
            }
        })
    }
}

fn address(spec: &ListenerSpec) -> String {
    format!("{}:{}", spec.host, spec.port)
}

/// `Payments`, or a template's instances in name order.
fn served(spec: &ListenerSpec) -> String {
    match &spec.single {
        Some(single) => single.clone(),
        None => spec
            .instances
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The default client, and one per node with TLS settings: a `uut`'s own, or a proxied node's proxy `ca`.
fn clients(
    plan: &LivePlan,
) -> Result<(reqwest::Client, BTreeMap<String, reqwest::Client>), String> {
    let timeout = http_out::REQUEST_TIMEOUT;
    let mut clients = BTreeMap::new();
    for uut in &plan.uuts {
        if let Some(tls) = &uut.tls {
            let client = http_out::client_with(timeout, true, Some(tls))?;
            clients.insert(uut.name.clone(), client);
        }
    }
    for spec in &plan.listeners {
        let (Some(node), Some(tls)) = (&spec.single, &spec.tls) else {
            continue;
        };
        if let (Some(ca), true) = (&tls.upstream_ca, plan.proxied.contains_key(node)) {
            let tls = crate::env::ClientTls {
                ca: Some(ca.clone()),
                ..crate::env::ClientTls::default()
            };
            clients.insert(
                node.clone(),
                http_out::client_with(timeout, true, Some(&tls))?,
            );
        }
    }
    Ok((http_out::client(timeout, true)?, clients))
}

/// A `LIVE_ERROR` from `node` when `answer` says the TLS handshake with it failed (once per cause and node).
fn tls_problem(
    answer: &sarita_arena::run::Inbound,
    node: &str,
    base: &str,
    reported: &crate::tls::Reported,
) -> Option<sarita_arena::run::Inbound> {
    let sarita_arena::run::Inbound::Response(message) = answer else {
        return None;
    };
    let error = message.payload.get("body")?.get("error")?.as_str()?;
    let (_, cause) = error.split_once(": TLS: ")?;
    let message = match reported.first(format!("node {node}|{cause}")) {
        Some(true) => format!("the TLS handshake with {node} at {base} failed: {cause}"),
        Some(false) => format!(
            "more TLS handshakes failed; only the first {} distinct failures of the run are reported",
            crate::tls::REPORT_LIMIT
        ),
        None => return None,
    };
    Some(sarita_arena::run::Inbound::Error {
        source: node.to_owned(),
        message,
    })
}
