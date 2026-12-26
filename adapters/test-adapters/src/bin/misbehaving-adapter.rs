// Copyright (c) 2026 the Sarita project authors

//! The misbehaving adapter (test-only): `misbehaving-adapter --mode <mode>` (modes in `misbehave.rs`), listening
//! on `ARENA_ADAPTER_SOCKET` (a Unix domain socket path, or `host:port`).

#![deny(unsafe_code)]

use sarita_arena_test_adapters::misbehave::{Mode, Service};
use sarita_arena_test_adapters::proto::wire::adapter_server::AdapterServer;
use tokio::net::TcpListener;
#[cfg(unix)]
use tokio::net::UnixListener;
use tokio_stream::wrappers::TcpListenerStream;
#[cfg(unix)]
use tokio_stream::wrappers::UnixListenerStream;

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = sarita_arena_test_adapters::arg(&args, "--mode").unwrap_or_default();
    let Some(mode) = Mode::parse(&name) else {
        let known: Vec<&str> = Mode::ALL.iter().map(|(n, _)| *n).collect();
        eprintln!(
            "misbehaving-adapter: --mode must be one of {}",
            known.join(", ")
        );
        return std::process::ExitCode::from(2);
    };
    eprintln!("misbehaving-adapter: mode {name}");
    if mode == Mode::NoSocket {
        std::future::pending::<()>().await;
    }
    if mode == Mode::IgnoreTerm {
        ignore_stop_request();
    }
    match serve(mode).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("misbehaving-adapter: {error}");
            std::process::ExitCode::from(2)
        }
    }
}

/// Ignores the graceful stop request: SIGTERM (Unix), Ctrl-Break (Windows).
#[cfg(unix)]
fn ignore_stop_request() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut term) => {
            tokio::spawn(async move {
                while term.recv().await.is_some() {
                    eprintln!("misbehaving-adapter: SIGTERM ignored");
                }
            });
        }
        Err(error) => eprintln!("misbehaving-adapter: cannot catch SIGTERM: {error}"),
    }
}

/// Ignores the graceful stop request: SIGTERM (Unix), Ctrl-Break (Windows).
#[cfg(windows)]
fn ignore_stop_request() {
    match tokio::signal::windows::ctrl_break() {
        Ok(mut brk) => {
            tokio::spawn(async move {
                while brk.recv().await.is_some() {
                    eprintln!("misbehaving-adapter: Ctrl-Break ignored");
                }
            });
        }
        Err(error) => eprintln!("misbehaving-adapter: cannot catch Ctrl-Break: {error}"),
    }
}

async fn serve(mode: Mode) -> Result<(), String> {
    let path = std::env::var_os("ARENA_ADAPTER_SOCKET").ok_or("ARENA_ADAPTER_SOCKET is not set")?;
    let size = 16 * 1024 * 1024;
    let service = AdapterServer::new(Service(mode))
        .max_decoding_message_size(size)
        .max_encoding_message_size(size);
    let router = tonic::transport::Server::builder().add_service(service);
    let pid = std::process::id();
    // `host:port`: plain TCP (Windows' local endpoint); anything else a Unix domain socket path.
    if let Some(address) = path
        .to_str()
        .and_then(|text| text.parse::<std::net::SocketAddr>().ok())
    {
        let listener = TcpListener::bind(address)
            .await
            .map_err(|e| format!("cannot listen: {e}"))?;
        eprintln!("pid {pid} listening on {address}");
        return router
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await
            .map_err(|e| e.to_string());
    }
    serve_socket(router, std::path::Path::new(&path)).await
}

#[cfg(unix)]
async fn serve_socket(
    router: tonic::transport::server::Router,
    path: &std::path::Path,
) -> Result<(), String> {
    let listener = UnixListener::bind(path).map_err(|e| format!("cannot listen: {e}"))?;
    eprintln!("pid {} listening on {}", std::process::id(), path.display());
    router
        .serve_with_incoming(UnixListenerStream::new(listener))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(not(unix))]
async fn serve_socket(
    _: tonic::transport::server::Router,
    path: &std::path::Path,
) -> Result<(), String> {
    Err(format!(
        "cannot listen on {}: Unix domain sockets are not available here (give host:port)",
        path.display()
    ))
}
