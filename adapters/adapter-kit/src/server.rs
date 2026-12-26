// Copyright (c) 2026 the Sarita project authors

//! Serving the adapter protocol: on the endpoint Arena names in `ARENA_ADAPTER_SOCKET` (a local adapter Arena
//! starts: a Unix domain socket path, or `host:port` on loopback), or on TCP with TLS (a remote adapter that is
//! already running; plain TCP only on loopback). A new [`Adapter`] value serves each session; `Describe` is answered
//! from the first one. SIGTERM or SIGINT (on Windows: Ctrl-C or Ctrl-Break) stops the server: each session finishes
//! (its [`Adapter::finish`] runs) and the process has a moment to end them cleanly.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
#[cfg(unix)]
use tokio::net::UnixListener;
use tokio::sync::watch;
use tokio_stream::wrappers::TcpListenerStream;
#[cfg(unix)]
use tokio_stream::wrappers::UnixListenerStream;
use tonic::transport::{Identity, ServerTlsConfig};

use crate::adapter::Adapter;
use crate::error::AdapterError;
use crate::proto::Description;
use crate::proto::adapter_server::AdapterServer;
use crate::service::Service;
use crate::session::{About, PROTOCOL_MINOR};
use crate::stopping::stopping;

/// The largest message in either direction, as Arena's.
const MAX_MESSAGE: usize = 16 * 1024 * 1024;
/// How long sessions have to end after SIGTERM before the server stops anyway.
const GRACE: Duration = Duration::from_secs(2);

/// Where to listen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listen {
    /// A Unix domain socket (a local adapter on Unix: [`Listen::from_env`]). Refused where there are none.
    Socket(PathBuf),
    /// Plain TCP, only on a loopback address (Arena refuses plain TCP elsewhere).
    Tcp(SocketAddr),
    /// TCP with TLS: the certificate chain and its private key, PEM files.
    Tls {
        /// The address (`0.0.0.0:7400`).
        address: SocketAddr,
        /// The certificate chain (PEM).
        certificate: PathBuf,
        /// The private key (PEM).
        key: PathBuf,
    },
}

impl Listen {
    /// The endpoint Arena named in `ARENA_ADAPTER_SOCKET` ([`Listen::endpoint`]).
    pub fn from_env() -> Result<Listen, AdapterError> {
        std::env::var_os("ARENA_ADAPTER_SOCKET")
            .map(|value| Listen::endpoint(&value))
            .ok_or(AdapterError::NoSocket)
    }

    /// A local adapter's endpoint as Arena gives it: `host:port` with an IP address (`127.0.0.1:50123`, `[::1]:7400`)
    /// is plain TCP ([`Listen::Tcp`]); anything else is the path of a Unix domain socket ([`Listen::Socket`]).
    pub fn endpoint(value: &std::ffi::OsStr) -> Listen {
        match value
            .to_str()
            .and_then(|text| text.parse::<SocketAddr>().ok())
        {
            Some(address) => Listen::Tcp(address),
            None => Listen::Socket(PathBuf::from(value)),
        }
    }
}

/// An adapter's gRPC server: `make` gives each session its [`Adapter`].
///
/// ```no_run
/// # use sarita_arena_adapter::{Adapter, Arena, Delivery, Failure, Node, Ready};
/// # struct Mine;
/// # impl Adapter for Mine {
/// #     async fn configure(&mut self, n: Vec<Node>, _: Arena) -> Result<Vec<Ready>, Failure> { Ok(Vec::new()) }
/// #     async fn deliver(&mut self, _: Delivery) {}
/// # }
/// use sarita_arena_adapter::{Listen, Server};
///
/// #[tokio::main]
/// async fn main() -> Result<(), sarita_arena_adapter::AdapterError> {
///     Server::new("my-adapter", "0.1.0", || Mine).serve(Listen::from_env()?).await
/// }
/// ```
pub struct Server<F> {
    make: Arc<F>,
    about: About,
}

impl<F, A> Server<F>
where
    F: Fn() -> A + Send + Sync + 'static,
    A: Adapter,
{
    /// A server named `name` (its version `version`) whose sessions `make()` serves.
    pub fn new(name: impl Into<String>, version: impl Into<String>, make: F) -> Server<F> {
        Server {
            make: Arc::new(make),
            about: About {
                name: name.into(),
                version: version.into(),
                token: None,
            },
        }
    }

    /// Refuses sessions (and `Describe`) whose token is not `token` (a remote adapter's shared secret; take it
    /// from the environment, never from a file Arena's users can read). An empty token means no check.
    #[must_use]
    pub fn token(mut self, token: impl Into<String>) -> Server<F> {
        let token = token.into();
        self.about.token = (!token.is_empty()).then_some(token);
        self
    }

    /// Listens on `listen`; serve with [`Bound::serve`] (the address is known in between).
    pub async fn bind(self, listen: Listen) -> Result<Bound<F>, AdapterError> {
        let listener = match listen {
            Listen::Socket(path) => socket(path)?,
            Listen::Tcp(address) => {
                if !address.ip().is_loopback() {
                    return Err(AdapterError::NotLoopback(address));
                }
                Listener::Tcp(tcp(address).await?, None)
            }
            Listen::Tls {
                address,
                certificate,
                key,
            } => {
                let read = |path: PathBuf| {
                    std::fs::read(&path).map_err(|source| AdapterError::Read { path, source })
                };
                let identity = Identity::from_pem(read(certificate)?, read(key)?);
                let tls = ServerTlsConfig::new().identity(identity);
                Listener::Tcp(tcp(address).await?, Some(tls))
            }
        };
        Ok(Bound {
            server: self,
            listener,
        })
    }

    /// Listens on `listen` and serves until SIGTERM or SIGINT (on Windows: Ctrl-C or Ctrl-Break).
    pub async fn serve(self, listen: Listen) -> Result<(), AdapterError> {
        self.bind(listen).await?.serve().await
    }
}

#[cfg(unix)]
fn socket(path: PathBuf) -> Result<Listener, AdapterError> {
    let listener = UnixListener::bind(&path).map_err(|source| AdapterError::Listen {
        place: path.display().to_string(),
        source,
    })?;
    Ok(Listener::Unix(listener, path))
}

/// No Unix domain sockets here: Arena gives a local adapter `host:port` instead.
#[cfg(not(unix))]
fn socket(path: PathBuf) -> Result<Listener, AdapterError> {
    Err(AdapterError::Listen {
        place: path.display().to_string(),
        source: std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Unix domain sockets are not available on this platform (give host:port)",
        ),
    })
}

async fn tcp(address: SocketAddr) -> Result<TcpListener, AdapterError> {
    TcpListener::bind(address)
        .await
        .map_err(|source| AdapterError::Listen {
            place: address.to_string(),
            source,
        })
}

enum Listener {
    #[cfg(unix)]
    Unix(UnixListener, PathBuf),
    Tcp(TcpListener, Option<ServerTlsConfig>),
}

/// A server that listens and is about to serve.
pub struct Bound<F> {
    server: Server<F>,
    listener: Listener,
}

impl<F, A> Bound<F>
where
    F: Fn() -> A + Send + Sync + 'static,
    A: Adapter,
{
    /// The TCP address it listens on (`None` for a Unix domain socket).
    pub fn local_addr(&self) -> Option<SocketAddr> {
        match &self.listener {
            Listener::Tcp(listener, _) => listener.local_addr().ok(),
            #[cfg(unix)]
            Listener::Unix(..) => None,
        }
    }

    /// Serves until SIGTERM or SIGINT (on Windows: Ctrl-C or Ctrl-Break). Says where it listens on stderr (`pid N
    /// listening on …`), which Arena records in the trace for a local adapter.
    pub async fn serve(self) -> Result<(), AdapterError> {
        let (stop_tx, stop) = watch::channel(false);
        let make = Arc::clone(&self.server.make);
        let description = Description {
            name: self.server.about.name.clone(),
            version: self.server.about.version.clone(),
            capabilities: make().capabilities().to_wire(),
            protocol_minor: PROTOCOL_MINOR,
        };
        let service = Service {
            make,
            about: self.server.about.clone(),
            description,
            stop: stop.clone(),
        };
        let service = AdapterServer::new(service)
            .max_decoding_message_size(MAX_MESSAGE)
            .max_encoding_message_size(MAX_MESSAGE);
        let signal = async move {
            stopping().await;
            let _ = stop_tx.send(true);
        };
        let mut stopped = stop.clone();
        let grace = async move {
            let _ = stopped.wait_for(|stop| *stop).await;
            tokio::time::sleep(GRACE).await;
        };
        let pid = std::process::id();
        let served = match self.listener {
            #[cfg(unix)]
            Listener::Unix(listener, path) => {
                eprintln!("pid {pid} listening on {}", path.display());
                let incoming = UnixListenerStream::new(listener);
                let router = tonic::transport::Server::builder().add_service(service);
                let result = tokio::select! {
                    result = router.serve_with_incoming_shutdown(incoming, signal) => result,
                    () = grace => Ok(()),
                };
                let _ = std::fs::remove_file(&path);
                result
            }
            Listener::Tcp(listener, tls) => {
                let address = listener
                    .local_addr()
                    .map_err(|e| AdapterError::Serve(e.to_string()))?;
                let shown = if tls.is_some() { " (TLS)" } else { "" };
                eprintln!("pid {pid} listening on {address}{shown}");
                let mut builder = tonic::transport::Server::builder();
                if let Some(tls) = tls {
                    builder = builder
                        .tls_config(tls)
                        .map_err(|e| AdapterError::Tls(e.to_string()))?;
                }
                let incoming = TcpListenerStream::new(listener);
                let router = builder.add_service(service);
                tokio::select! {
                    result = router.serve_with_incoming_shutdown(incoming, signal) => result,
                    () = grace => Ok(()),
                }
            }
        };
        served.map_err(|e| AdapterError::Serve(e.to_string()))
    }
}
