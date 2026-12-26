// Copyright (c) 2026 the Sarita project authors

//! HTTP listeners of mocks and proxies (Swift `MockListener`), on Axum. A template's listener routes by the first
//! path segment (`POST /Device3/devices/3/store` reaches `Device3` as `POST /devices/3/store`); a single mock or a
//! proxied node gets paths unchanged. Request bodies are limited to [`BODY_LIMIT`] (larger ones get 413). A request
//! waits, parked by the dispatcher, until the mock answers, the run ends, or its client gives up (then
//! `Command::GaveUp`). The accept loop, TLS and the fate of a connection are in `serve.rs`.
//!
//! With several `uut`s, a path that begins `/~from/<Name>` naming one of them (`ListenerSpec::sources`) is
//! attributed to that name and seen without the prefix; `X-Arena-Source` still comes first. A prefix that names no
//! `uut` is left in the path and noted once.

mod serve;
mod source;

use std::collections::{BTreeMap, BTreeSet};
use std::net::TcpListener as StdListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use axum::Extension;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use self::serve::{Conn, accept_loop, handshake_failed};
use self::source::sender;
use crate::body::{self, BODY_LIMIT, is_per_connection};
use crate::bridge::{Command, GaveUp, HttpAnswer, HttpWaiter, Incoming, MockReply, Reply};
use crate::env::ListenerSpec;
use crate::tls::{Reported, TlsServer};

#[derive(Clone)]
pub(crate) struct Route {
    pub(crate) single: Option<String>,
    pub(crate) instances: BTreeSet<String>,
    pub(crate) default_source: String,
    pub(crate) sources: BTreeSet<String>,
    pub(crate) commands: UnboundedSender<Command>,
    pub(crate) tickets: Arc<AtomicU64>,
    /// Who the listener's notes come from (the mock, the template or the proxied node).
    pub(crate) subject: String,
    pub(crate) told_unknown_source: Arc<AtomicBool>,
}

/// A running listener: its server task and the signal that stops it.
pub(crate) struct Listener {
    stop: Option<watch::Sender<bool>>,
    task: JoinHandle<()>,
}

/// What the listeners of one run share: ticket numbers and the handshake failures already reported.
#[derive(Debug, Clone, Default)]
pub(crate) struct Shared {
    /// The next ticket of a waiting request.
    pub(crate) tickets: Arc<AtomicU64>,
    /// Handshake failures already reported.
    pub(crate) reported: Reported,
}

impl Listener {
    /// Serves `socket` (already bound) for `spec` until stopped. Must be called inside the live runtime.
    pub(crate) fn start(
        spec: &ListenerSpec,
        socket: StdListener,
        commands: UnboundedSender<Command>,
        shared: &Shared,
    ) -> Result<Listener, String> {
        let tls = spec.tls.as_ref().map(TlsServer::new).transpose()?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        let listener = tokio::net::TcpListener::from_std(socket).map_err(|e| e.to_string())?;
        let subject = spec.single.clone().unwrap_or_else(|| {
            spec.key
                .rsplit(' ')
                .next()
                .unwrap_or_default()
                .trim_end_matches("[*]")
                .to_owned()
        });
        let route = Route {
            single: spec.single.clone(),
            instances: spec.instances.clone(),
            default_source: spec.default_source.clone(),
            sources: spec.sources.clone(),
            commands: commands.clone(),
            tickets: Arc::clone(&shared.tickets),
            subject: subject.clone(),
            told_unknown_source: Arc::new(AtomicBool::new(false)),
        };
        let app = Router::new()
            .fallback(handle)
            .layer(DefaultBodyLimit::max(BODY_LIMIT))
            .with_state(route);
        let failed = handshake_failed(spec.base_url(), subject, commands, shared.reported.clone());
        let (stop, stopped) = watch::channel(false);
        let task = tokio::spawn(accept_loop(listener, app, tls, failed, stopped));
        Ok(Listener {
            stop: Some(stop),
            task,
        })
    }

    /// Stops accepting and waits (at most 2 s) until the server has closed its connections; then ends it.
    pub(crate) async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(true);
        }
        if tokio::time::timeout(Duration::from_secs(3), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
            let _ = (&mut self.task).await;
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Never left serving: dropping a listener that was not stopped ends its task.
        self.task.abort();
    }
}

/// Reports, when its handler is dropped before the request was answered, that the client gave up.
struct WaitGuard {
    commands: UnboundedSender<Command>,
    ticket: u64,
    since: Instant,
    done: bool,
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        if !self.done {
            let gave_up = GaveUp {
                ticket: self.ticket,
                adapter: None,
                waited: self.since.elapsed(),
            };
            let _ = self.commands.send(Command::GaveUp(gave_up));
        }
    }
}

async fn handle(
    State(route): State<Route>,
    Extension(conn): Extension<Conn>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    let mut fields = BTreeMap::new();
    for (name, value) in &headers {
        let text = String::from_utf8_lossy(value.as_bytes()).into_owned();
        fields.insert(name.as_str().to_lowercase(), text);
    }
    let (path, named) = sender(&route, uri.path());
    let path = path.as_str();
    let Some((target, inner)) = target(&route, path) else {
        let error = format!("no mock at {path}");
        let body = [(
            "error".to_owned(),
            sarita_arena::value::Value::String(error),
        )];
        return reply(MockReply {
            status: 404,
            headers: BTreeMap::new(),
            body: sarita_arena::value::Value::Object(body.into()),
        });
    };
    let full_path = match uri.query() {
        Some(query) => format!("{inner}?{query}"),
        None => inner,
    };
    let source = fields
        .get("x-arena-source")
        .cloned()
        .or(named)
        .unwrap_or_else(|| route.default_source.clone());
    let (answer, answered) = oneshot::channel();
    let ticket = route.tickets.fetch_add(1, Ordering::Relaxed);
    let incoming = Incoming {
        source,
        target,
        method: method.as_str().to_owned(),
        path: full_path,
        headers: fields,
        body: body::decode(&bytes),
        reply: Reply::Http(HttpWaiter { ticket, answer }),
        tls: conn.tls.clone(),
        source_time: None,
    };
    if route.commands.send(Command::Incoming(incoming)).is_err() {
        return reply(MockReply::unavailable("the Arena run has ended".into()));
    }
    let mut guard = WaitGuard {
        commands: route.commands.clone(),
        ticket,
        since: Instant::now(),
        done: false,
    };
    let answered = answered.await;
    guard.done = true;
    match answered {
        Ok(HttpAnswer::Reply(answer)) => reply(answer),
        Ok(HttpAnswer::Close) => {
            // The connection's task drops the connection, and this handler with it, without an answer.
            conn.close.notify_one();
            std::future::pending().await
        }
        Err(_) => reply(MockReply::unavailable("the Arena run has ended".into())),
    }
}

/// The mock instance and the path it sees.
fn target(route: &Route, path: &str) -> Option<(String, String)> {
    if let Some(single) = &route.single {
        return Some((single.clone(), path.to_owned()));
    }
    let trimmed = path.trim_start_matches('/');
    let (first, rest) = match trimmed.split_once('/') {
        Some((first, rest)) => (first, Some(rest)),
        None => (trimmed, None),
    };
    if !route.instances.contains(first) {
        return None;
    }
    let inner = rest.map_or_else(|| "/".to_owned(), |rest| format!("/{rest}"));
    Some((first.to_owned(), inner))
}

fn reply(answer: MockReply) -> Response {
    let (text, content_type) = body::encode(&answer.body);
    // A mock's `Respond` is checked (100–599), a hand-made RESPONSE message is not; 1xx is no final answer either.
    let status = u16::try_from(answer.status)
        .ok()
        .and_then(|code| StatusCode::from_u16(code).ok())
        .filter(|code| (200..=599).contains(&code.as_u16()))
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut headers = HeaderMap::new();
    if let Some(content_type) = content_type {
        headers.insert("content-type", HeaderValue::from_static(content_type));
    }
    for (name, value) in &answer.headers {
        if is_per_connection(name) {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            headers.insert(name, value);
        }
    }
    (status, headers, text).into_response()
}
