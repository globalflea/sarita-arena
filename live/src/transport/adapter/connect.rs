// Copyright (c) 2026 the Sarita project authors

//! Reaching an adapter. Local: the program started as a UUT is (its own process group, output lines into the trace,
//! stopped by TERM then KILL, registered for interruption) with its endpoint in `ARENA_ADAPTER_SOCKET`. On Unix
//! that is a socket in a private folder (mode 0700), then a bounded wait for the socket and a gRPC channel over it;
//! on Windows a free loopback port, `127.0.0.1:<port>` (`local_tcp.rs`). Remote: TLS (rustls with ring; the webpki
//! roots, as reqwest's, plus an optional private `ca`), or plain TCP to a loopback address. Every channel has HTTP/2
//! keep-alive pings.

use std::collections::BTreeMap;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::Instant;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Endpoint};

#[cfg(unix)]
use super::local_socket::{PrivateDir, unix_channel, wait_for_socket};
use crate::env::{AdapterPlace, AdapterSpec, RemoteAddress, UutSpec};
use crate::interrupts::InterruptHandle;
use crate::process::UutProcess;

/// HTTP/2 keep-alive: a ping after this much quiet, …
const KEEP_ALIVE: Duration = Duration::from_secs(10);
/// … and the link counts as dropped when its answer takes longer than this.
const KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(20);

/// Where a local adapter listens: a socket in its private folder (Unix), or a loopback port (Windows).
enum LocalEnd {
    #[cfg(unix)]
    Socket(PrivateDir, PathBuf),
    #[cfg(windows)]
    Tcp(std::net::SocketAddr),
}

impl LocalEnd {
    #[cfg(unix)]
    fn create(interrupts: Option<InterruptHandle>) -> Result<LocalEnd, String> {
        let dir = PrivateDir::create(interrupts)
            .map_err(|e| format!("cannot create its socket folder: {e}"))?;
        let socket = dir.0.join("adapter.sock");
        Ok(LocalEnd::Socket(dir, socket))
    }

    #[cfg(windows)]
    fn create(_: Option<InterruptHandle>) -> Result<LocalEnd, String> {
        super::local_tcp::free_port()
            .map(LocalEnd::Tcp)
            .map_err(|e| format!("cannot find a free loopback port: {e}"))
    }

    /// The value of `ARENA_ADAPTER_SOCKET`: the socket's path, or `127.0.0.1:<port>`.
    fn env_value(&self) -> String {
        match self {
            #[cfg(unix)]
            LocalEnd::Socket(_, socket) => socket.display().to_string(),
            #[cfg(windows)]
            LocalEnd::Tcp(address) => address.to_string(),
        }
    }

    /// A channel to the adapter once it listens, within the start limit.
    async fn connect(&self, process: &UutProcess, deadline: Instant) -> Result<Channel, String> {
        match self {
            #[cfg(unix)]
            LocalEnd::Socket(_, socket) => {
                wait_for_socket(process, socket, deadline).await?;
                unix_channel(socket.clone(), deadline).await
            }
            #[cfg(windows)]
            LocalEnd::Tcp(address) => {
                super::local_tcp::channel(*address, Some(process), deadline).await
            }
        }
    }
}

/// The value of `ARENA_ADAPTER_SOCKET` a local adapter is given here (the Windows tests' view of `LocalEnd`).
#[cfg(all(test, windows))]
pub(super) fn windows_end_for_tests() -> String {
    LocalEnd::create(None)
        .map(|end| end.env_value())
        .unwrap_or_else(|e| e)
}

/// Held by this crate's tests while they start a process, and while a socket test holds a listener it means to
/// close: a child forked meanwhile would inherit the listener until it execs, and keep it listening.
#[cfg(test)]
pub(super) static SPAWNING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A local adapter's process and where it listens.
pub(crate) struct LocalAdapter {
    process: UutProcess,
    end: LocalEnd,
}

impl LocalAdapter {
    /// Where it listens, for messages: `socket in <folder>`, or `tcp://127.0.0.1:<port>`.
    pub(crate) fn place(&self) -> String {
        match &self.end {
            #[cfg(unix)]
            LocalEnd::Socket(dir, _) => format!("socket in {}", dir.0.display()),
            #[cfg(windows)]
            LocalEnd::Tcp(address) => format!("tcp://{address}"),
        }
    }

    /// Stops the process group (TERM, then KILL after 5 s) and removes the socket's folder; whether it ended on
    /// TERM.
    pub(crate) async fn stop(mut self) -> bool {
        // The socket's folder goes with `self.end`, dropped on return, after the process has stopped.
        self.process.stop().await
    }
}

/// `exited (status N) before <what>`, with its last output, once `process` has exited.
pub(super) fn ended(process: &UutProcess, before: &str) -> Option<String> {
    let status = process.exit_status()?;
    let last = process.last_output();
    let tail = if last.is_empty() {
        String::new()
    } else {
        format!("; last output: {}", last.join(" | "))
    };
    Some(format!("exited (status {status}) before {before}{tail}"))
}

/// Starts or reaches the adapter of `spec` within its start limit (`deadline`). A local adapter that was started
/// is given back with the error too, so the caller can stop it.
pub(crate) async fn open(
    spec: &AdapterSpec,
    interrupts: Option<InterruptHandle>,
    output: &UnboundedSender<Inbound>,
    deadline: Instant,
) -> (Result<Channel, String>, Option<LocalAdapter>) {
    match &spec.place {
        AdapterPlace::Local { command, cwd, env } => {
            let end = match LocalEnd::create(interrupts.clone()) {
                Ok(end) => end,
                Err(e) => return (Err(e), None),
            };
            let mut env: BTreeMap<String, String> = env.clone();
            env.insert("ARENA_ADAPTER_SOCKET".into(), end.env_value());
            let process_spec = UutSpec {
                name: spec.name.clone(),
                url: String::new(),
                protocol: String::new(),
                via: None,
                described: None,
                listen: None,
                receiver: None,
                capture_bytes: false,
                start: Some(command.clone()),
                cwd: cwd.clone(),
                env,
                ready: None,
                ready_timeout: Duration::ZERO,
                reset: None,
                events_path: String::new(),
                capture_logs: true,
                tls: None,
                control: Default::default(),
            };
            let mut local = LocalAdapter {
                process: UutProcess::new(process_spec, interrupts),
                end,
            };
            // Its output goes to the run from the first line on.
            local.process.attach(Some(output.clone()));
            if let Err(e) = local.process.start() {
                return (Err(e.to_string()), Some(local));
            }
            let channel = local.end.connect(&local.process, deadline).await;
            (channel, Some(local))
        }
        AdapterPlace::Remote { address, ca, .. } => {
            (remote_channel(address, ca.as_deref(), deadline).await, None)
        }
    }
}

pub(super) fn endpoint(uri: &str) -> Result<Endpoint, String> {
    Ok(Endpoint::from_shared(uri.to_owned())
        .map_err(|e| e.to_string())?
        .http2_keep_alive_interval(KEEP_ALIVE)
        .keep_alive_timeout(KEEP_ALIVE_TIMEOUT)
        .keep_alive_while_idle(true)
        .tcp_nodelay(true))
}

/// The pause before a refused connection to a local adapter's socket is tried again.
pub(super) const RETRY: Duration = Duration::from_millis(20);

/// Whether `error` (or one of its causes) is a refused connection.
pub(super) fn refused(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if let Some(io) = error.downcast_ref::<std::io::Error>()
            && io.kind() == std::io::ErrorKind::ConnectionRefused
        {
            return true;
        }
        cause = error.source();
    }
    false
}

async fn remote_channel(
    address: &RemoteAddress,
    ca: Option<&Path>,
    deadline: Instant,
) -> Result<Channel, String> {
    let host = if address.host.contains(':') {
        format!("[{}]", address.host)
    } else {
        address.host.clone()
    };
    let scheme = if address.tls { "https" } else { "http" };
    let shown = format!(
        "{}://{host}:{}",
        if address.tls { "tls" } else { "tcp" },
        address.port
    );
    let mut endpoint = endpoint(&format!("{scheme}://{host}:{}", address.port))?;
    if address.tls {
        let mut tls = ClientTlsConfig::new()
            .with_webpki_roots()
            .domain_name(address.host.clone());
        if let Some(ca) = ca {
            let pem = std::fs::read(ca)
                .map_err(|e| format!("cannot read its ca {}: {e}", ca.display()))?;
            tls = tls.ca_certificate(Certificate::from_pem(pem));
        }
        endpoint = endpoint.tls_config(tls).map_err(|e| describe(&e))?;
    }
    let left = deadline.saturating_duration_since(Instant::now());
    let endpoint = endpoint.connect_timeout(left);
    let connect = endpoint.connect();
    match tokio::time::timeout_at(deadline, connect).await {
        Ok(Ok(channel)) => Ok(channel),
        Ok(Err(e)) => Err(format!("cannot connect to {shown}: {}", describe(&e))),
        Err(_) => Err(format!("cannot connect to {shown} in time (startTimeout)")),
    }
}

/// An error with its causes.
pub(crate) fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let line = cause.to_string();
        if !text.contains(&line) {
            text.push_str(": ");
            text.push_str(&line);
        }
        source = cause.source();
    }
    text
}
