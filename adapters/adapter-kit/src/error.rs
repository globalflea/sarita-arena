// Copyright (c) 2026 the Sarita project authors

//! What can go wrong for an adapter.

use std::net::SocketAddr;
use std::path::PathBuf;

/// An error of this crate.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AdapterError {
    /// The adapter was started without `ARENA_ADAPTER_SOCKET` (Arena sets it for a local adapter).
    #[error("ARENA_ADAPTER_SOCKET is not set (Arena sets it when it starts a local adapter)")]
    NoSocket,
    /// Listening failed.
    #[error("cannot listen on {place}: {source}")]
    Listen {
        /// The socket path or address.
        place: String,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// A certificate or key file could not be read.
    #[error("cannot read {}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// The TLS set-up was refused.
    #[error("TLS: {0}")]
    Tls(String),
    /// Plain TCP was asked for on an address that is not loopback (Arena speaks plain TCP only to loopback).
    #[error("plain TCP only on a loopback address, not {0}: use TLS")]
    NotLoopback(SocketAddr),
    /// The gRPC server failed.
    #[error("the server failed: {0}")]
    Serve(String),
    /// The session has ended (Arena finished it, or the link dropped): nothing more can be sent.
    #[error("the session has ended")]
    SessionEnded,
    /// Too many messages are waiting (a bounded queue is full).
    #[error("too many {0} waiting")]
    Overloaded(&'static str),
}
