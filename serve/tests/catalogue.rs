// Copyright (c) 2026 the Sarita project authors

//! `/catalogue` and `/catalogue/sources`: what is found under the root, both kinds of catalogue, the filter and the cut.
//! (`catalogue_refusals.rs`: that nothing outside the root is read, and the errors.)

mod common;

use common::sources::{PACK, body, sources, write};
use common::{get_json, start};
use sarita_arena::contract::{Catalogue, MAX_ENTRIES};
use serde_json::{Value as Json, json};

#[tokio::test]
async fn sources_are_the_specifications_and_packs_under_the_root() {
    let (base, root) = sources("catalogue-sources");
    write(&root, "old.json", r#"{ "swagger": "2.0", "paths": {} }"#);
    write(&root, "node_modules/x/openapi.yaml", "openapi: 3.0.0");
    write(
        &root,
        "Protocols/broken/protocol.awire",
        "protocol \"broken\" {",
    );
    write(&base, "outside.yaml", "openapi: 3.0.0");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(base.join("outside.yaml"), root.join("link.yaml")).unwrap();
        std::os::unix::fs::symlink(&base, root.join("up")).unwrap();
        write(&base, "pack/protocol.awire", PACK);
        std::os::unix::fs::symlink(base.join("pack"), root.join("Protocols/linked")).unwrap();
    }
    let server = start(&root, None).await;
    let (status, found) = get_json(&server, "/api/v1/catalogue/sources").await;
    assert_eq!(
        (status, &found["truncated"]),
        (200, &json!(false)),
        "{found}"
    );
    let sources = found["sources"].as_array().unwrap();
    let files: Vec<&Json> = sources.iter().filter(|s| s["kind"] == "openapi").collect();
    assert_eq!(files.len(), 2, "{found}");
    let old = (
        &files[0]["path"],
        &files[0]["version"],
        &files[0]["supported"],
    );
    assert_eq!(old, (&json!("old.json"), &json!("2.0"), &json!(false)));
    let service = (
        &files[1]["path"],
        &files[1]["version"],
        &files[1]["supported"],
    );
    assert_eq!(
        service,
        (&json!("api/service.yaml"), &json!("3.0.0"), &json!(true))
    );
    let pack = |name: &str| sources.iter().find(|s| s["name"] == name).unwrap();
    assert_eq!(pack("levels")["valid"], true);
    assert_eq!(pack("broken")["valid"], false);
    let place = pack("broken")["problems"][0]["location"].as_str().unwrap();
    assert!(
        place.starts_with("Protocols/broken/protocol.awire:1:"),
        "{place}"
    );
    if cfg!(unix) {
        let linked = pack("linked")["problems"][0]["message"].as_str().unwrap();
        assert!(linked.contains("leads outside the root"), "{linked}");
    }
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_specification_and_a_pack_have_the_same_kind_of_catalogue() {
    let (_base, root) = sources("catalogue-both");
    let server = start(&root, None).await;
    let (status, service) = get_json(&server, "/api/v1/catalogue?path=api/service.yaml").await;
    assert_eq!(status, 200, "{service}");
    assert_eq!(
        service["source"],
        json!({ "kind": "openapi", "name": "api/service.yaml" })
    );
    assert_eq!(
        (&service["title"], &service["version"]),
        (&json!("Service"), &json!("1.2.3"))
    );
    assert_eq!(
        (&service["problems"], &service["total"]),
        (&json!([]), &json!(2))
    );
    // The reference left the file's folder, not the root; its fields are in the file's order.
    let fields = body(&service)["fields"].as_array().unwrap();
    assert_eq!(
        (&fields[0]["name"], &fields[1]["name"]),
        (&json!("z"), &json!("a"))
    );
    // The command line's reader gives the same.
    let mut from_disk = Catalogue::load(&root.join("api/service.yaml"), None)
        .unwrap()
        .to_json();
    from_disk["source"]["name"] = json!("api/service.yaml");
    assert_eq!(from_disk, service);

    let (status, levels) = get_json(&server, "/api/v1/catalogue?protocol=levels").await;
    assert_eq!(status, 200, "{levels}");
    assert_eq!(
        levels["source"],
        json!({ "kind": "protocol", "name": "levels" })
    );
    let level = &body(&levels)["fields"][0]["fields"][0];
    assert_eq!(
        (&level["path"], &level["maximum"]),
        (&json!("part.level"), &json!(255))
    );
    let keys = |json: &Json| {
        json.as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&levels), keys(&service));
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_large_catalogue_is_cut_and_narrowed_by_a_filter() {
    let (_base, root) = sources("catalogue-large");
    let count = MAX_ENTRIES + 5;
    let paths: String = (0..count)
        .map(|n| format!("  /things/{n}: {{ get: {{}} }}\n"))
        .collect();
    write(
        &root,
        "large.yaml",
        &format!("openapi: 3.1.0\npaths:\n{paths}"),
    );
    let server = start(&root, None).await;
    let (_, all) = get_json(&server, "/api/v1/catalogue?path=large.yaml").await;
    assert_eq!(all["entries"].as_array().unwrap().len(), MAX_ENTRIES);
    assert_eq!(
        (&all["truncated"], &all["total"]),
        (&json!(true), &json!(count))
    );
    let (_, some) = get_json(
        &server,
        "/api/v1/catalogue?path=large.yaml&filter=THINGS/50",
    )
    .await;
    assert_eq!(
        (&some["truncated"], &some["total"]),
        (&json!(false), &json!(6))
    );
    let (_, one) = get_json(
        &server,
        "/api/v1/catalogue?path=api/service.yaml&filter=is+up",
    )
    .await;
    assert_eq!(
        (&one["total"], &one["entries"][0]["id"]),
        (&json!(1), &json!("GET /status"))
    );
    server.stop().await.unwrap();
}
