// Copyright (c) 2026 the Sarita project authors

//! A listener's own accept loop (it replaced `axum::serve`, which can neither end a connection without an answer
//! nor tell when a client closes one): one task accepts; each connection gets a task that does the TLS handshake if
//! the listener serves TLS, then serves the listener's router with Hyper's HTTP/1 server, as `axum::serve` did.
//!
//! A connection's fate is decided in its task, by whichever comes first:
//! - Hyper finishes with it (the client closed an idle connection, or asked to close);
//! - a handler asks for it to be closed ([`Conn::close`]: `CloseConnection`, or a request left open on purpose when
//!   the run ends): the connection is dropped at once, without an HTTP answer;
//! - the client closes its side while a request waits (a read finds the end of the stream): dropped too, and the
//!   waiting handler, dropped with it, reports that the client gave up;
//! - the listener stops: Hyper shuts the connection down gracefully (an idle one closes at once).
//!
//! Limits: at most [`MAX_CONNECTIONS`] at a time (further clients wait in the system's backlog), a TLS handshake of at
//! most [`HANDSHAKE_LIMIT`], and on stopping, [`STOP_LIMIT`] for connections to finish before they are ended.

use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use sarita_arena::value::Value;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::UnboundedSender;

use crate::bridge::Command;
use crate::tls::{Reported, TlsServer};

/// The most connections a listener serves at once.
pub(crate) const MAX_CONNECTIONS: usize = 1024;
/// The longest a TLS handshake may take.
pub(crate) const HANDSHAKE_LIMIT: Duration = Duration::from_secs(10);
/// How long a stopping listener lets its connections finish.
pub(crate) const STOP_LIMIT: Duration = Duration::from_secs(2);

/// What a request's handler knows of its connection.
#[derive(Clone)]
pub(crate) struct Conn {
    /// `request.tls` of its requests (`null` on plain HTTP).
    pub(crate) tls: Value,
    /// Ends the connection at once, without an answer.
    pub(crate) close: Arc<Notify>,
}

/// Why a TLS handshake failed, for the listener to report: the client's address and the cause in plain words.
pub(crate) type HandshakeFailed = Arc<dyn Fn(SocketAddr, String) + Send + Sync>;

/// Reports a failed handshake as a `LIVE_ERROR` from the listener's node, once per client address and cause.
pub(crate) fn handshake_failed(
    url: String,
    subject: String,
    commands: UnboundedSender<Command>,
    reported: Reported,
) -> HandshakeFailed {
    Arc::new(move |peer, cause| {
        let key = format!("listener {url}|{}|{cause}", peer.ip());
        let message = match reported.first(key) {
            Some(true) => format!(
                "the TLS handshake of a client at {} with the listener {url} failed: {cause}",
                peer.ip()
            ),
            Some(false) => format!(
                "more TLS handshakes failed; only the first {} distinct failures of the run are reported",
                crate::tls::REPORT_LIMIT
            ),
            None => return,
        };
        let error = Inbound::Error {
            source: subject.clone(),
            message,
        };
        let _ = commands.send(Command::Report(error));
    })
}

/// Accepts on `listener` until `stop` changes, serving `app` on each connection.
pub(crate) async fn accept_loop(
    listener: TcpListener,
    app: Router,
    tls: Option<TlsServer>,
    failed: HandshakeFailed,
    mut stop: watch::Receiver<bool>,
) {
    let mut connections = JoinSet::new();
    loop {
        let room = connections.len() < MAX_CONNECTIONS;
        tokio::select! {
            _ = stop.changed() => break,
            accepted = listener.accept(), if room => match accepted {
                Ok((stream, peer)) => {
                    let task = connection(stream, peer, app.clone(), tls.clone(), failed.clone(), stop.clone());
                    connections.spawn(task);
                }
                // Out of file descriptors and the like: try again shortly rather than spin.
                Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
            },
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
    drop(listener);
    let finished = async { while connections.join_next().await.is_some() {} };
    if tokio::time::timeout(STOP_LIMIT, finished).await.is_err() {
        connections.shutdown().await;
    }
}

async fn connection(
    stream: TcpStream,
    peer: SocketAddr,
    app: Router,
    tls: Option<TlsServer>,
    failed: HandshakeFailed,
    stop: watch::Receiver<bool>,
) {
    let _ = stream.set_nodelay(true);
    let Some(server) = tls else {
        serve(stream, app, Value::Null, stop).await;
        return;
    };
    match tokio::time::timeout(HANDSHAKE_LIMIT, server.acceptor.accept(stream)).await {
        Ok(Ok(stream)) => {
            let seen = crate::tls::seen(stream.get_ref().1);
            serve(stream, app, seen, stop).await;
        }
        Ok(Err(error)) => {
            let cause = crate::tls::cause_of(&error).unwrap_or_else(|| error.to_string());
            failed(peer, cause);
        }
        Err(_) => failed(
            peer,
            format!(
                "the client did not finish the handshake within {} s",
                HANDSHAKE_LIMIT.as_secs()
            ),
        ),
    }
}

/// Serves one connection until Hyper is done with it, a handler closes it, the client closes its side, or the
/// listener stops.
async fn serve<I>(io: I, app: Router, tls: Value, mut stop: watch::Receiver<bool>)
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let close = Arc::new(Notify::new());
    let ended = Arc::new(Notify::new());
    let conn = Conn {
        tls,
        close: Arc::clone(&close),
    };
    let service = TowerToHyperService::new(app.layer(axum::Extension(conn)));
    let io = TokioIo::new(WatchEnd {
        inner: io,
        ended: Arc::clone(&ended),
    });
    let served = hyper::server::conn::http1::Builder::new()
        .serve_connection(io, service)
        .with_upgrades();
    tokio::pin!(served);
    let mut stopping = false;
    loop {
        tokio::select! {
            _ = served.as_mut() => return,
            () = close.notified() => return,
            () = ended.notified() => return,
            _ = stop.changed(), if !stopping => {
                stopping = true;
                served.as_mut().graceful_shutdown();
            }
        }
    }
}

/// The connection's stream, telling when a read finds its end (the client closed its side) or fails.
struct WatchEnd<I> {
    inner: I,
    ended: Arc<Notify>,
}

impl<I: AsyncRead + Unpin> AsyncRead for WatchEnd<I> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.inner).poll_read(cx, buf);
        let at_end = match &polled {
            Poll::Ready(Ok(())) => buf.filled().len() == before && buf.remaining() > 0,
            Poll::Ready(Err(_)) => true,
            Poll::Pending => false,
        };
        if at_end {
            self.ended.notify_one();
        }
        polled
    }
}

impl<I: AsyncWrite + Unpin> AsyncWrite for WatchEnd<I> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
