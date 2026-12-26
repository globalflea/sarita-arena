// Copyright (c) 2026 the Sarita project authors

//! `no_token` (`serve --no-token`, for a container's published port): without it a non-loopback address still needs
//! a token; with it the server answers the API and the web interface without one, to Host headers that name a
//! loopback host with any port (a published port can differ from the bound one) and to no other name.

mod common;

use std::net::SocketAddr;

use common::{config, fixture, raw};
use sarita_arena_serve::{ServeError, Server, UiFiles};

static FILES: &[(&str, &[u8])] = &[
    (
        "index.html",
        b"<!doctype html><html><body><div id=\"app\"></div></body></html>",
    ),
    ("assets/app-1a2b3c.js", b"console.log('ui');\n"),
];

/// A server on `0.0.0.0:0` with `no_token`, serving the injected interface.
async fn open_server(root: &std::path::Path) -> Server {
    let mut open = config(root, None);
    open.listen = "0.0.0.0:0".parse().unwrap();
    open.no_token = true;
    Server::start_with_ui(open, UiFiles::from_static(FILES))
        .await
        .unwrap()
}

/// `GET path` on the server's port over loopback with the given Host header.
async fn get_as(server: &Server, path: &str, host: &str) -> String {
    let address = SocketAddr::from(([127, 0, 0, 1], server.address().port()));
    raw(
        address,
        &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
    )
    .await
}

#[tokio::test]
async fn without_no_token_a_non_loopback_address_is_still_refused() {
    let (_base, root) = fixture("no-token-off");
    let mut open = config(&root, None);
    open.listen = "0.0.0.0:0".parse().unwrap();
    assert!(!open.no_token);
    let refused = Server::start(open).await;
    assert!(
        matches!(refused, Err(ServeError::TokenRequired(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn with_no_token_the_api_and_the_interface_answer_without_a_token() {
    let (_base, root) = fixture("no-token-on");
    let server = open_server(&root).await;
    assert!(server.address().ip().is_unspecified());
    let port = server.address().port();
    // The bound port, and another one as a published port would give.
    for host in [
        format!("localhost:{port}"),
        "127.0.0.1:54321".to_owned(),
        "localhost:8080".to_owned(),
        format!("[::1]:{port}"),
    ] {
        let info = get_as(&server, "/api/v1/info", &host).await;
        assert!(info.starts_with("HTTP/1.1 200"), "{host}: {info}");
        assert!(info.contains(r#""api":"v1""#), "{info}");
        let page = get_as(&server, "/", &host).await;
        assert!(page.starts_with("HTTP/1.1 200"), "{host}: {page}");
        assert!(page.contains(r#"<div id="app">"#), "{page}");
        let asset = get_as(&server, "/assets/app-1a2b3c.js", &host).await;
        assert!(asset.starts_with("HTTP/1.1 200"), "{host}: {asset}");
    }
    server.stop().await.unwrap();
}

#[tokio::test]
async fn with_no_token_other_host_names_are_refused() {
    let (_base, root) = fixture("no-token-host");
    let server = open_server(&root).await;
    let port = server.address().port();
    for host in [
        format!("rebound.example:{port}"),
        format!("0.0.0.0:{port}"),
        "machine.example:8080".to_owned(),
    ] {
        for path in ["/api/v1/info", "/"] {
            let answer = get_as(&server, path, &host).await;
            assert!(answer.starts_with("HTTP/1.1 403"), "{host}{path}: {answer}");
            assert!(answer.contains(r#""kind":"forbidden""#), "{answer}");
        }
    }
    server.stop().await.unwrap();
}

#[tokio::test]
async fn no_token_changes_nothing_with_a_token_or_on_loopback() {
    let (_base, root) = fixture("no-token-token");
    let mut with_token = config(&root, Some("s3cret"));
    with_token.listen = "0.0.0.0:0".parse().unwrap();
    with_token.no_token = true;
    let server = Server::start(with_token).await.unwrap();
    let port = server.address().port();
    let answer = get_as(&server, "/api/v1/info", &format!("localhost:{port}")).await;
    assert!(answer.starts_with("HTTP/1.1 401"), "{answer}");
    server.stop().await.unwrap();
    let mut loopback = config(&root, None);
    loopback.no_token = true;
    let server = Server::start(loopback).await.unwrap();
    let port = server.address().port();
    let answer = get_as(&server, "/", "localhost:1").await;
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    let answer = get_as(&server, "/api/v1/info", &format!("localhost:{port}")).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    server.stop().await.unwrap();
}
