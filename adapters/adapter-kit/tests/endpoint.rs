// Copyright (c) 2026 the Sarita project authors

//! The endpoint Arena gives a local adapter in `ARENA_ADAPTER_SOCKET`: `host:port` is plain TCP, anything else a
//! Unix domain socket path. (Serving on it end to end is tested from Arena's side: the live crate's
//! `local_tcp_tests.rs` starts the echo adapter on a loopback port.)

use std::ffi::OsStr;
use std::path::PathBuf;

use sarita_arena_adapter::Listen;

#[test]
fn a_loopback_address_with_a_port_is_plain_tcp() {
    assert_eq!(
        Listen::endpoint(OsStr::new("127.0.0.1:50123")),
        Listen::Tcp("127.0.0.1:50123".parse().unwrap())
    );
    assert_eq!(
        Listen::endpoint(OsStr::new("[::1]:7400")),
        Listen::Tcp("[::1]:7400".parse().unwrap())
    );
}

#[test]
fn a_path_is_a_unix_domain_socket() {
    assert_eq!(
        Listen::endpoint(OsStr::new("/tmp/arena-1-0000abcd/adapter.sock")),
        Listen::Socket(PathBuf::from("/tmp/arena-1-0000abcd/adapter.sock"))
    );
}

#[test]
fn a_host_without_a_port_is_taken_as_a_path_not_as_tcp() {
    assert_eq!(
        Listen::endpoint(OsStr::new("127.0.0.1")),
        Listen::Socket(PathBuf::from("127.0.0.1"))
    );
}

#[tokio::test]
async fn a_server_bound_to_a_loopback_endpoint_reports_its_port() {
    let listen = Listen::endpoint(OsStr::new("127.0.0.1:0"));
    let bound = sarita_arena_adapter::Server::new("probe", "0", || Idle)
        .bind(listen)
        .await
        .unwrap();
    let address = bound.local_addr().unwrap();
    assert!(address.ip().is_loopback());
    assert_ne!(address.port(), 0);
}

/// A Unix domain socket path is refused where there are none, naming the form to give instead.
#[cfg(windows)]
#[tokio::test]
async fn a_socket_path_is_refused_on_windows() {
    let listen = Listen::endpoint(OsStr::new(r"C:\Temp\adapter.sock"));
    let error = sarita_arena_adapter::Server::new("probe", "0", || Idle)
        .bind(listen)
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("host:port"), "{error}");
}

/// An adapter that serves no node.
struct Idle;

impl sarita_arena_adapter::Adapter for Idle {
    async fn configure(
        &mut self,
        _: Vec<sarita_arena_adapter::Node>,
        _: sarita_arena_adapter::Arena,
    ) -> Result<Vec<sarita_arena_adapter::Ready>, sarita_arena_adapter::Failure> {
        Ok(Vec::new())
    }

    async fn deliver(&mut self, _: sarita_arena_adapter::Delivery) {}
}
