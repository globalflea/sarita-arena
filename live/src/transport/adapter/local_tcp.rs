// Copyright (c) 2026 the Sarita project authors

//! A local adapter over loopback TCP, Windows' form of the local
//! endpoint: a free port on 127.0.0.1, found by binding port 0 and releasing it, is handed to the adapter as
//! `127.0.0.1:<port>` in `ARENA_ADAPTER_SOCKET`; a refused connection is tried again until the adapter listens, exits,
//! or the start limit passes. Plain TCP, no TLS and no secret: enough for this local link of a test
//! tool. On Unix local adapters keep their Unix domain socket, and this module is used only by its tests, which run
//! it against a real adapter.

#![cfg_attr(not(windows), allow(dead_code))]

use std::net::{Ipv4Addr, SocketAddr};

use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tokio::time::Instant;
use tonic::transport::{Channel, Uri};

use super::connect::{RETRY, describe, ended, endpoint, refused};
use crate::process::UutProcess;

/// A loopback address with a port that was free a moment ago. Another program can take the port between this
/// release and the adapter's bind: the adapter then cannot listen and exits, and the start fails saying so.
pub(super) fn free_port() -> std::io::Result<SocketAddr> {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.local_addr()
}

/// A gRPC channel to `address` once something listens there. A refused connection is tried again every 20 ms until
/// the start limit, unless `process` (the adapter) has exited meanwhile.
pub(super) async fn channel(
    address: SocketAddr,
    process: Option<&UutProcess>,
    deadline: Instant,
) -> Result<Channel, String> {
    let mut refusal = None;
    loop {
        let connector = tower::service_fn(move |_: Uri| async move {
            let stream = TcpStream::connect(address).await?;
            stream.set_nodelay(true)?;
            Ok::<_, std::io::Error>(TokioIo::new(stream))
        });
        // The authority is not used: the connector always opens `address`.
        let endpoint = endpoint(&format!("http://{address}"))?;
        let connect = endpoint.connect_with_connector(connector);
        match tokio::time::timeout_at(deadline, connect).await {
            Ok(Ok(channel)) => return Ok(channel),
            Ok(Err(e)) if refused(&e) => {
                let before = format!("listening on {address}");
                if let Some(ended) = process.and_then(|process| ended(process, &before)) {
                    return Err(ended);
                }
                let problem = format!("cannot connect to {address}: {}", describe(&e));
                if Instant::now() + RETRY >= deadline {
                    return Err(problem);
                }
                refusal = Some(problem);
                tokio::time::sleep(RETRY).await;
            }
            Ok(Err(e)) => return Err(format!("cannot connect to {address}: {}", describe(&e))),
            // A pause can end after the limit: what the last try said is still the reason.
            Err(_) => {
                return Err(refusal.unwrap_or_else(|| {
                    format!("cannot connect to {address} in time (startTimeout)")
                }));
            }
        }
    }
}

#[cfg(test)]
#[path = "local_tcp_tests.rs"]
mod tests;
