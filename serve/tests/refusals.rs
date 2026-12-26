// Copyright (c) 2026 the Sarita project authors

//! What serve mode refuses: paths out of the root (403), a missing or wrong token (401), a foreign Host header
//! (403), an oversized declared body (413), a non-loopback address without a token (at start); and that a stop
//! ends the server promptly.

mod common;

use std::time::{Duration, Instant};

use common::{assert_error, config, fixture, get, get_json, raw, start};
use sarita_arena_serve::{ServeError, Server};
use serde_json::Value as Json;

#[tokio::test]
async fn paths_out_of_the_root_are_forbidden_on_every_endpoint() {
    let (base, root) = fixture("escapes");
    let server = start(&root, None).await;
    let absolute = base.join("outside.txt");
    let mut paths = vec![
        "..".to_owned(),
        "../outside.txt".to_owned(),
        "%2e%2e%2Foutside.txt".to_owned(),
        "Scenarios%2F..%2F..%2Foutside.txt".to_owned(),
        absolute.to_str().unwrap().replace('/', "%2F"),
        "%2Fetc%2Fhosts".to_owned(),
    ];
    if cfg!(unix) {
        paths.push("out.txt".to_owned());
    }
    for path in &paths {
        for endpoint in ["file?path=", "trace?path=", "report?path=", "files?dir="] {
            let (status, error) = get_json(&server, &format!("/api/v1/{endpoint}{path}")).await;
            assert_error(status, &error, 403, "forbidden");
            assert!(!error.to_string().contains("outside\""), "{error}");
        }
    }
    // A symlink inside that stays inside is followed.
    if cfg!(unix) {
        let (status, file) = get_json(&server, "/api/v1/file?path=in.txt").await;
        assert_eq!(status, 200, "{file}");
        assert_eq!(file["text"], "plain text\n");
    }
    let (status, error) = get_json(&server, "/api/v1/file?path=%FF").await;
    assert_error(status, &error, 400, "bad_request");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_token_is_required_when_the_server_has_one() {
    let (_base, root) = fixture("token");
    let server = start(&root, Some("s3cret")).await;
    for token in [None, Some("wrong"), Some("s3cre")] {
        let (status, body) = get(&server, "/api/v1/info", token).await;
        let error: Json = serde_json::from_str(&body).unwrap();
        assert_error(status, &error, 401, "unauthorized");
    }
    let (status, _) = get(&server, "/api/v1/info", Some("s3cret")).await;
    assert_eq!(status, 200);
    // Every path, not only the interface's.
    let (status, _) = get(&server, "/", None).await;
    assert_eq!(status, 401);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn the_host_header_must_name_this_server() {
    let (_base, root) = fixture("host");
    let server = start(&root, None).await;
    let port = server.address().port();
    let request =
        |host: &str| format!("GET /api/v1/info HTTP/1.1\r\n{host}Connection: close\r\n\r\n");
    for host in [
        format!("localhost:{port}"),
        format!("127.0.0.1:{port}"),
        format!("[::1]:{port}"),
    ] {
        let answer = raw(server.address(), &request(&format!("Host: {host}\r\n"))).await;
        assert!(answer.starts_with("HTTP/1.1 200"), "{host}: {answer}");
    }
    for host in [
        format!("evil.example:{port}"),
        format!("localhost:{}", port.wrapping_add(1)),
        "localhost".to_owned(),
    ] {
        let answer = raw(server.address(), &request(&format!("Host: {host}\r\n"))).await;
        assert!(answer.starts_with("HTTP/1.1 403"), "{host}: {answer}");
        assert!(answer.contains(r#""kind":"forbidden""#), "{answer}");
        assert!(
            !answer
                .to_ascii_lowercase()
                .contains("access-control-allow-origin"),
            "{answer}"
        );
    }
    let answer = raw(server.address(), "GET /api/v1/info HTTP/1.0\r\n\r\n").await;
    assert!(
        answer.starts_with("HTTP/1.0 403") || answer.starts_with("HTTP/1.1 403"),
        "{answer}"
    );
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_declared_body_over_one_mebibyte_is_refused() {
    let (_base, root) = fixture("body");
    let server = start(&root, None).await;
    let port = server.address().port();
    let answer = raw(
        server.address(),
        &format!("GET /api/v1/info HTTP/1.1\r\nHost: localhost:{port}\r\nContent-Length: 1048577\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
    assert!(answer.contains(r#""kind":"too_large""#), "{answer}");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_non_loopback_address_needs_a_token_and_a_root_must_exist() {
    let (base, root) = fixture("start");
    let mut open = config(&root, None);
    open.listen = "0.0.0.0:0".parse().unwrap();
    assert!(matches!(
        Server::start(open.clone()).await,
        Err(ServeError::TokenRequired(_))
    ));
    open.token = Some(String::new());
    assert!(matches!(
        Server::start(open).await,
        Err(ServeError::TokenRequired(_))
    ));
    let missing = config(&base.join("nothing"), None);
    assert!(matches!(
        Server::start(missing).await,
        Err(ServeError::Root { .. })
    ));
    let file = config(&base.join("outside.txt"), None);
    assert!(matches!(
        Server::start(file).await,
        Err(ServeError::Root { .. })
    ));
}

#[tokio::test]
async fn stopping_ends_the_server_promptly_even_with_an_idle_connection() {
    let (_base, root) = fixture("stop");
    let server = start(&root, None).await;
    let address = server.address();
    // A pooled keep-alive connection stays open after this request.
    let client = common::client();
    let response = client
        .get(format!("http://{address}/api/v1/info"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 200);
    let started = Instant::now();
    server.stop().await.unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "stop took {:?}",
        started.elapsed()
    );
    assert!(
        tokio::net::TcpStream::connect(address).await.is_err(),
        "still accepting after stop"
    );
    drop(client);
}
