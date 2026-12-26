// Copyright (c) 2026 the Sarita project authors

//! The server as a value: started on an address (port 0 allowed), stopped gracefully; and the command line's
//! entry point, which runs one until SIGINT or SIGTERM.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use thiserror::Error;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::guard::Guard;
use crate::root::Root;
use crate::routes::{AppState, router};
use crate::ui::UiFiles;

/// The address served when none is given.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:7600";
/// How long a stop waits for open requests before closing the remaining connections.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// What a server is started with.
#[derive(Debug, Clone)]
pub struct ServeConfig {
    /// The address to bind (port 0: any free port).
    pub listen: SocketAddr,
    /// The root folder (canonicalised at start).
    pub root: PathBuf,
    /// The token every request must carry (`Authorization: Bearer …`); required for a non-loopback address unless
    /// `no_token` is set. An empty token counts as none.
    pub token: Option<String>,
    /// Serve a non-loopback address without a token (`serve --no-token`, for a container's published port): anyone
    /// who can reach the port can use the server, and the Host header must name a loopback host (any port, as a
    /// published port can differ from the bound one) or the listen address itself. No effect on a loopback address.
    pub no_token: bool,
    /// The program's name, for `/info`.
    pub name: String,
    /// The program's version, for `/info`.
    pub version: String,
    /// The Cargo features built into the program, for `/info`.
    pub features: Vec<String>,
}

/// Why a server could not start or stopped with an error.
#[derive(Debug, Error)]
pub enum ServeError {
    /// The root folder does not exist or is not a folder.
    #[error("the root {path} cannot be served: {source}")]
    Root {
        /// The root as given.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A non-loopback address without a token.
    #[error(
        "listening on {0} (not a loopback address) needs a token: give --token-env NAME with the environment variable NAME set to a secret, or --no-token to serve without one (for example inside a container)"
    )]
    TokenRequired(SocketAddr),
    /// The address cannot be bound.
    #[error("cannot listen on {address}: {source}")]
    Bind {
        /// The address.
        address: SocketAddr,
        /// Why.
        source: io::Error,
    },
    /// The async runtime cannot be started.
    #[error("cannot start the async runtime: {0}")]
    Runtime(io::Error),
    /// The server stopped with an I/O error.
    #[error("the server stopped with an error: {0}")]
    Serve(io::Error),
}

/// A running server.
#[derive(Debug)]
pub struct Server {
    address: SocketAddr,
    root: PathBuf,
    stop: oneshot::Sender<()>,
    task: JoinHandle<io::Result<()>>,
}

impl Server {
    /// Checks `config`, binds and starts serving on the current Tokio runtime, with the web interface embedded at
    /// build time ([`UiFiles::embedded`]).
    ///
    /// # Errors
    /// A root that is not a folder, a non-loopback address without a token (unless `no_token`), an address that
    /// cannot be bound.
    pub async fn start(config: ServeConfig) -> Result<Server, ServeError> {
        Server::start_with_ui(config, UiFiles::embedded()).await
    }

    /// As [`Server::start`], serving `ui` at `/` instead of the embedded interface.
    ///
    /// # Errors
    /// As [`Server::start`].
    pub async fn start_with_ui(config: ServeConfig, ui: UiFiles) -> Result<Server, ServeError> {
        let token = config.token.filter(|t| !t.is_empty());
        let open = token.is_none() && !config.listen.ip().is_loopback();
        if open && !config.no_token {
            return Err(ServeError::TokenRequired(config.listen));
        }
        let root = Root::new(&config.root).map_err(|source| ServeError::Root {
            path: config.root.clone(),
            source,
        })?;
        let listener = tokio::net::TcpListener::bind(config.listen)
            .await
            .map_err(|source| ServeError::Bind {
                address: config.listen,
                source,
            })?;
        let address = listener.local_addr().map_err(|source| ServeError::Bind {
            address: config.listen,
            source,
        })?;
        let info = json!({
            "name": config.name,
            "version": config.version,
            "features": config.features,
            "root": root.path().to_string_lossy(),
            "permissions": { "live": false, "edit": false },
            "api": "v1",
        });
        let root_path = root.path().to_path_buf();
        let state = AppState {
            root: Arc::new(root),
            info: Arc::new(info),
            ui,
        };
        let app = router(
            state,
            Arc::new(Guard {
                listen: address,
                token,
                open,
            }),
        );
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = stopped.await;
                })
                .await
        });
        Ok(Server {
            address,
            root: root_path,
            stop,
            task,
        })
    }

    /// The bound address (with the port chosen when port 0 was asked for).
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The URL served, such as `http://127.0.0.1:7600/`.
    pub fn url(&self) -> String {
        format!("http://{}/", self.address)
    }

    /// The canonical root folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Stops accepting, lets open requests finish (at most a few seconds), then closes what is left.
    ///
    /// # Errors
    /// The server had stopped with an I/O error.
    pub async fn stop(self) -> Result<(), ServeError> {
        let Server { stop, mut task, .. } = self;
        let _ = stop.send(());
        match tokio::time::timeout(STOP_GRACE, &mut task).await {
            Ok(Ok(result)) => result.map_err(ServeError::Serve),
            Ok(Err(_)) => Ok(()),
            Err(_) => {
                task.abort();
                Ok(())
            }
        }
    }
}

/// Runs a server on its own runtime until SIGINT or SIGTERM, then stops it gracefully. `ready` is called once it
/// listens (the command line prints the URL there).
///
/// # Errors
/// As [`Server::start`] and [`Server::stop`]; the runtime cannot be started.
pub fn serve_until_signal(
    config: ServeConfig,
    ready: impl FnOnce(&Server),
) -> Result<(), ServeError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(ServeError::Runtime)?;
    runtime.block_on(async {
        let server = Server::start(config).await?;
        ready(&server);
        until_signal().await;
        server.stop().await
    })
}

/// Waits for SIGINT (Ctrl-C) or, on Unix, SIGTERM. A signal that cannot be listened for is never awaited.
async fn until_signal() {
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}
