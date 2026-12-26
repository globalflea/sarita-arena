// Copyright (c) 2026 the Sarita project authors

//! The web interface at `/`: files with their content types and cache policies, the client-side routing
//! fallback, `/api` kept ahead of it, the guard over it, and the security headers on every answer. Against an
//! injected set of files (and the embedded one only where any set will do), so the tests never need `web/dist`.

mod common;

use common::{assert_error, client, config, fixture, raw, start};
use sarita_arena_serve::{Server, UiFiles};
use serde_json::Value as Json;

const INDEX: &[u8] = b"<!doctype html><html><head><script type=\"module\" src=\"/assets/app-1a2b3c.js\"></script></head><body><div id=\"app\"></div></body></html>";
static FILES: &[(&str, &[u8])] = &[
    ("index.html", INDEX),
    ("assets/app-1a2b3c.js", b"console.log('ui');\n"),
    ("assets/app-4d5e6f.css", b"body { margin: 0; }\n"),
    (
        "favicon.svg",
        b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    ),
];

async fn start_ui(root: &std::path::Path, token: Option<&str>) -> Server {
    Server::start_with_ui(config(root, token), UiFiles::from_static(FILES))
        .await
        .unwrap()
}

/// `GET path`: status, the named headers (empty when absent) and the body.
async fn fetch(server: &Server, path: &str, names: &[&str]) -> (u16, Vec<String>, String) {
    let response = client()
        .get(format!("http://{}{path}", server.address()))
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    let headers = names
        .iter()
        .map(|name| {
            response
                .headers()
                .get(*name)
                .map(|value| value.to_str().unwrap().to_owned())
                .unwrap_or_default()
        })
        .collect();
    (status, headers, response.text().await.unwrap())
}

#[tokio::test]
async fn the_root_serves_the_embedded_page_as_html() {
    let (_base, root) = fixture("ui-embedded");
    let server = start(&root, None).await;
    let (status, headers, body) = fetch(&server, "/", &["content-type", "cache-control"]).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers, ["text/html; charset=utf-8", "no-cache"]);
    assert!(body.contains("<html"), "{body}");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn files_are_served_with_their_content_type_and_cache_policy() {
    let (_base, root) = fixture("ui-files");
    let server = start_ui(&root, None).await;
    let names = ["content-type", "cache-control"];
    let (status, headers, body) = fetch(&server, "/", &names).await;
    assert_eq!((status, body.as_bytes()), (200, INDEX));
    assert_eq!(headers, ["text/html; charset=utf-8", "no-cache"]);
    let (status, headers, body) = fetch(&server, "/assets/app-1a2b3c.js", &names).await;
    assert_eq!((status, body.as_str()), (200, "console.log('ui');\n"));
    assert_eq!(
        headers,
        [
            "text/javascript; charset=utf-8",
            "public, max-age=31536000, immutable"
        ]
    );
    let (status, headers, _) = fetch(&server, "/assets/app-4d5e6f.css", &names).await;
    assert_eq!(status, 200);
    assert_eq!(headers[0], "text/css; charset=utf-8");
    let (status, headers, _) = fetch(&server, "/favicon.svg", &names).await;
    assert_eq!(status, 200);
    assert_eq!(headers, ["image/svg+xml", "no-cache"]);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn unknown_interface_paths_fall_back_to_the_index_page() {
    let (_base, root) = fixture("ui-fallback");
    let server = start_ui(&root, None).await;
    for path in ["/trace", "/run/42", "/elsewhere?x=1", "/apiary"] {
        let (status, headers, body) =
            fetch(&server, path, &["content-type", "cache-control"]).await;
        assert_eq!((status, body.as_bytes()), (200, INDEX), "{path}");
        assert_eq!(headers, ["text/html; charset=utf-8", "no-cache"], "{path}");
    }
    // A missing hashed asset is a 404, never the page.
    let (status, _, body) = fetch(&server, "/assets/gone-000000.js", &[]).await;
    let error: Json = serde_json::from_str(&body).unwrap();
    assert_error(status, &error, 404, "not_found");
    // The interface answers GET only.
    let response = client()
        .post(format!("http://{}/trace", server.address()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 405);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn unknown_api_paths_still_answer_the_json_error() {
    let (_base, root) = fixture("ui-api");
    let server = start_ui(&root, None).await;
    for path in [
        "/api",
        "/api/",
        "/api/v1/nothing",
        "/api/v1/info/extra",
        "/api/v2/info",
        "/api/x/y/z",
    ] {
        let (status, headers, body) = fetch(&server, path, &["content-type"]).await;
        let error: Json =
            serde_json::from_str(&body).unwrap_or_else(|e| panic!("{path}: {e}: {body}"));
        assert_error(status, &error, 404, "not_found");
        assert_eq!(headers, ["application/json"], "{path}");
    }
    let (status, _, body) = fetch(&server, "/api/v1/info", &[]).await;
    assert_eq!(status, 200);
    assert!(body.contains(r#""api":"v1""#), "{body}");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn the_guard_covers_the_interface() {
    let (_base, root) = fixture("ui-guard");
    let server = start_ui(&root, None).await;
    for path in ["/", "/assets/app-1a2b3c.js", "/trace"] {
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: evil.example:{}\r\nConnection: close\r\n\r\n",
            server.address().port()
        );
        let answer = raw(server.address(), &request).await;
        assert!(answer.starts_with("HTTP/1.1 403"), "{path}: {answer}");
        assert!(answer.contains(r#""kind":"forbidden""#), "{path}: {answer}");
        assert!(!answer.contains("<html"), "{path}: {answer}");
    }
    server.stop().await.unwrap();
    let token = start_ui(&root, Some("s3cret")).await;
    let (status, _, body) = fetch(&token, "/", &[]).await;
    assert_eq!(status, 401, "{body}");
    assert!(!body.contains("<html"), "{body}");
    token.stop().await.unwrap();
}

#[tokio::test]
async fn every_answer_carries_the_security_headers() {
    let (_base, root) = fixture("ui-headers");
    let server = start_ui(&root, None).await;
    let names = [
        "content-security-policy",
        "x-content-type-options",
        "referrer-policy",
    ];
    for path in [
        "/",
        "/assets/app-1a2b3c.js",
        "/trace",
        "/api/v1/info",
        "/api/nothing",
    ] {
        let (_, headers, _) = fetch(&server, path, &names).await;
        assert!(
            headers[0].starts_with("default-src 'self';"),
            "{path}: {headers:?}"
        );
        assert!(
            headers[0].contains("script-src 'self'"),
            "{path}: {headers:?}"
        );
        assert!(
            headers[0].contains("frame-ancestors 'none'"),
            "{path}: {headers:?}"
        );
        assert!(!headers[0].contains("unsafe-inline"), "{path}: {headers:?}");
        assert_eq!(headers[1], "nosniff", "{path}");
        assert_eq!(headers[2], "no-referrer", "{path}");
    }
    let request = format!(
        "GET / HTTP/1.1\r\nHost: evil.example:{}\r\nConnection: close\r\n\r\n",
        server.address().port()
    );
    let refused = raw(server.address(), &request).await.to_ascii_lowercase();
    assert!(
        refused.contains("x-content-type-options: nosniff"),
        "{refused}"
    );
    server.stop().await.unwrap();
}
