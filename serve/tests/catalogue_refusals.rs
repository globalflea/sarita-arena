// Copyright (c) 2026 the Sarita project authors

//! `/catalogue`: nothing outside the root is read, by a request or by a reference inside a file, and no URL is fetched;
//! what has no catalogue is answered with the interface's error shape.

mod common;

use common::sources::{PACK, SERVICE, body, sources, write};
use common::{assert_error, get_json, start};
use sarita_arena::contract::MAX_CATALOGUE_BYTES;
use serde_json::json;

#[tokio::test]
async fn nothing_outside_the_root_is_read_and_no_url_is_fetched() {
    let (base, root) = sources("catalogue-escapes");
    write(
        &base,
        "secret.yaml",
        "openapi: 3.0.0\nItem: { type: object, properties: { hidden: { type: string } } }",
    );
    write(&base, "secret.awire", "struct Part { hidden: u8 }\n");
    let absolute = base.join("secret.yaml").to_str().unwrap().to_owned();
    let mut references = vec!["../../secret.yaml".to_owned(), absolute.clone()];
    let mut requests = vec!["../secret.yaml".to_owned(), absolute];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(base.join("secret.yaml"), root.join("api/link.yaml")).unwrap();
        references.push("link.yaml".to_owned());
        requests.push("api/link.yaml".to_owned());
    }
    let server = start(&root, None).await;
    for path in requests {
        let path = path.replace('/', "%2F");
        let (status, error) = get_json(&server, &format!("/api/v1/catalogue?path={path}")).await;
        assert_error(status, &error, 403, "forbidden");
    }
    for reference in references {
        write(
            &root,
            "api/bad.yaml",
            &SERVICE.replace("../common/item.yaml", &reference),
        );
        let (status, found) = get_json(&server, "/api/v1/catalogue?path=api/bad.yaml").await;
        assert_eq!(
            (status, &body(&found)["raw"]),
            (200, &json!(true)),
            "{found}"
        );
        let reason = body(&found)["reason"].as_str().unwrap();
        assert!(
            reason.contains("leads outside the root"),
            "{reference}: {reason}"
        );
        assert_eq!(found["problems"][0]["message"], reason);
        assert!(!found.to_string().contains("hidden"), "{found}");
    }
    // A URL: this very server would answer, and is not asked.
    let url = format!("{}api/v1/info", server.url());
    write(
        &root,
        "api/bad.yaml",
        &SERVICE.replace("../common/item.yaml", &url),
    );
    let (_, found) = get_json(&server, "/api/v1/catalogue?path=api/bad.yaml").await;
    let reason = body(&found)["reason"].as_str().unwrap();
    assert!(
        reason.starts_with("a remote reference is not followed"),
        "{reason}"
    );

    write(
        &root,
        "Protocols/levels/protocol.awire",
        &PACK.replace("../../common/part", "../../../secret"),
    );
    let (status, error) = get_json(&server, "/api/v1/catalogue/sources").await;
    assert_eq!(status, 200);
    assert!(
        error.to_string().contains("leads outside the root"),
        "{error}"
    );
    assert!(!error.to_string().contains("hidden"), "{error}");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn what_has_no_catalogue_is_answered_with_the_error_shape() {
    let (_base, root) = sources("catalogue-errors");
    write(&root, "old.yaml", "swagger: '2.0'");
    write(&root, "bad.yaml", "openapi: 3.0.0\npaths: { a: [ }");
    write(&root, "huge.yaml", &"#".repeat(MAX_CATALOGUE_BYTES + 1));
    write(&root, "Protocols/again/protocol.awire", PACK);
    write(
        &root,
        "Protocols/broken/protocol.awire",
        "protocol \"broken\" {",
    );
    let server = start(&root, None).await;
    for (query, status, kind, message) in [
        ("", 400, "bad_request", "either 'path'"),
        (
            "?path=old.yaml&protocol=levels",
            400,
            "bad_request",
            "either 'path'",
        ),
        ("?path=none.yaml", 404, "not_found", "none.yaml"),
        ("?path=api", 400, "bad_request", "folder"),
        ("?path=binary.bin", 415, "unsupported", "UTF-8"),
        ("?path=old.yaml", 422, "invalid", "Swagger 2.0"),
        ("?path=other.json", 422, "invalid", "no OpenAPI document"),
        ("?path=bad.yaml", 422, "invalid", "cannot read bad.yaml"),
        ("?path=huge.yaml", 413, "too_large", "larger than"),
        ("?protocol=none", 404, "not_found", "known: "),
        ("?protocol=levels", 422, "invalid", "two protocol packs"),
        ("?protocol=broken", 422, "invalid", "broken"),
    ] {
        let (found, error) = get_json(&server, &format!("/api/v1/catalogue{query}")).await;
        assert_error(found, &error, status, kind);
        let said = error["error"]["message"].as_str().unwrap();
        assert!(said.contains(message), "{query}: {said}");
        let place = match query {
            "?path=bad.yaml" => "bad.yaml:2:",
            "?protocol=broken" => "Protocols/broken/protocol.awire:1:",
            _ => continue,
        };
        let location = error["error"]["location"].as_str().unwrap();
        assert!(location.starts_with(place), "{location}");
    }
    server.stop().await.unwrap();
}
