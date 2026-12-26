// Copyright (c) 2026 the Sarita project authors

//! The echo adapter (test-only): `echo-adapter [--token T] [--without BINARY,RESET,…] [--faults]
//! [--tls <dir> | --tcp <dir>]`. Without `--tls`/`--tcp` it listens on `ARENA_ADAPTER_SOCKET`, as a local adapter
//! started by Arena. With them it listens on a free loopback port and writes `<dir>/address` (and, for TLS, a test
//! certificate authority to `<dir>/ca.pem`), for a test that plays a remote adapter.

#![deny(unsafe_code)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use sarita_arena_adapter::{AdapterError, Listen, Server};
use sarita_arena_test_adapters::echo::Echo;
use sarita_arena_test_adapters::{arg, echo_settings};

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match serve(&args).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("echo-adapter: {error}");
            std::process::ExitCode::from(2)
        }
    }
}

async fn serve(args: &[String]) -> Result<(), String> {
    let settings = echo_settings(args)?;
    let token = settings.token.clone();
    let server = Server::new("echo-adapter", env!("CARGO_PKG_VERSION"), move || {
        Echo::new(settings.clone())
    })
    .token(token);
    let loopback = SocketAddr::from(([127, 0, 0, 1], 0));
    let (listen, dir) = if let Some(dir) = arg(args, "--tls").map(PathBuf::from) {
        let made = sarita_arena_test_adapters::tls::make().map_err(|e| e.to_string())?;
        write(&dir.join("cert.pem"), &made.cert_pem)?;
        write(&dir.join("key.pem"), &made.key_pem)?;
        write(&dir.join("ca.pem"), &made.ca_pem)?;
        let listen = Listen::Tls {
            address: loopback,
            certificate: dir.join("cert.pem"),
            key: dir.join("key.pem"),
        };
        (listen, Some(dir))
    } else if let Some(dir) = arg(args, "--tcp").map(PathBuf::from) {
        (Listen::Tcp(loopback), Some(dir))
    } else {
        (Listen::from_env().map_err(|e| e.to_string())?, None)
    };
    let bound = server.bind(listen).await.map_err(|e| e.to_string())?;
    if let (Some(dir), Some(address)) = (dir, bound.local_addr()) {
        write(&dir.join("address"), &address.to_string())?;
    }
    bound.serve().await.map_err(|e: AdapterError| e.to_string())
}

/// Writes `text` to `path` at once (a reader never sees half of it).
fn write(path: &Path, text: &str) -> Result<(), String> {
    let partial = path.with_extension("partial");
    std::fs::write(&partial, text)
        .map_err(|e| format!("cannot write {}: {e}", partial.display()))?;
    std::fs::rename(&partial, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}
