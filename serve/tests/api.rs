// Copyright (c) 2026 the Sarita project authors

//! The endpoints of serve mode against a running server on a free loopback port: shapes, kinds, paging and filters.

mod common;

use common::{assert_error, fixture, get, get_json, start};
use serde_json::Value as Json;

#[tokio::test]
async fn info_names_the_tool_and_its_root() {
    let (_base, root) = fixture("info");
    let server = start(&root, None).await;
    let (status, info) = get_json(&server, "/api/v1/info").await;
    assert_eq!(status, 200);
    assert_eq!(info["name"], "sarita-arena-runner");
    assert_eq!(info["version"], "0.0.0-test");
    assert_eq!(info["features"], serde_json::json!(["serve"]));
    assert_eq!(
        info["root"],
        std::fs::canonicalize(&root).unwrap().to_str().unwrap()
    );
    assert_eq!(
        info["permissions"],
        serde_json::json!({ "live": false, "edit": false })
    );
    assert_eq!(info["api"], "v1");
    assert!(server.url().starts_with("http://127.0.0.1:"));
    server.stop().await.unwrap();
}

#[tokio::test]
async fn files_lists_one_folder_with_kinds() {
    let (_base, root) = fixture("files");
    let server = start(&root, None).await;
    let (status, listing) = get_json(&server, "/api/v1/files").await;
    assert_eq!(status, 200, "{listing}");
    assert_eq!(listing["dir"], "");
    assert_eq!(listing["truncated"], false);
    let entries = listing["entries"].as_array().unwrap();
    let kinds: Vec<(String, String)> = entries
        .iter()
        .map(|e| {
            (
                e["name"].as_str().unwrap().to_owned(),
                e["kind"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let mut want = vec![
        ("Scenarios", "folder"),
        ("bad.jsonl", "trace"),
        ("big.txt", "other"),
        ("binary.bin", "other"),
        ("env.arena", "environment"),
        ("notes.txt", "other"),
        ("other.json", "other"),
        ("report.json", "report"),
        ("rules.grl", "mock"),
        ("suite.arena", "suite"),
        ("trace.jsonl", "trace"),
    ];
    // A symlink is listed when it stays inside the root (in.txt), never when it leads out (out.txt).
    if cfg!(unix) {
        want.insert(5, ("in.txt", "other"));
    }
    let want: Vec<(String, String)> = want
        .into_iter()
        .map(|(n, k)| (n.to_owned(), k.to_owned()))
        .collect();
    assert_eq!(kinds, want);
    let folder = &entries[0];
    assert_eq!(folder["size"], Json::Null);
    assert_eq!(folder["path"], "Scenarios");
    let notes = entries.iter().find(|e| e["name"] == "notes.txt").unwrap();
    assert_eq!(notes["size"], 11);
    assert!(
        notes["modified"]
            .as_u64()
            .is_some_and(|ms| ms > 1_600_000_000_000),
        "{notes}"
    );
    let (_, sub) = get_json(&server, "/api/v1/files?dir=Scenarios").await;
    assert_eq!(sub["dir"], "Scenarios");
    assert_eq!(sub["entries"][0]["path"], "Scenarios/s.arena");
    assert_eq!(sub["entries"][0]["kind"], "scenario");
    let (status, error) = get_json(&server, "/api/v1/files?dir=notes.txt").await;
    assert_error(status, &error, 400, "bad_request");
    let (status, error) = get_json(&server, "/api/v1/files?dir=nothing").await;
    assert_error(status, &error, 404, "not_found");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn file_answers_text_with_its_kind_and_refuses_large_or_binary_files() {
    let (_base, root) = fixture("file");
    let server = start(&root, None).await;
    let (status, file) = get_json(&server, "/api/v1/file?path=Scenarios%2Fs.arena").await;
    assert_eq!(status, 200, "{file}");
    assert_eq!(file["path"], "Scenarios/s.arena");
    assert_eq!(file["kind"], "scenario");
    assert_eq!(file["text"], common::SCENARIO);
    assert_eq!(file["size"], common::SCENARIO.len());
    let (status, error) = get_json(&server, "/api/v1/file?path=big.txt").await;
    assert_error(status, &error, 413, "too_large");
    let (status, error) = get_json(&server, "/api/v1/file?path=binary.bin").await;
    assert_error(status, &error, 415, "unsupported");
    let (status, error) = get_json(&server, "/api/v1/file?path=Scenarios").await;
    assert_error(status, &error, 400, "bad_request");
    let (status, error) = get_json(&server, "/api/v1/file?path=missing.txt").await;
    assert_error(status, &error, 404, "not_found");
    let (status, error) = get_json(&server, "/api/v1/file").await;
    assert_error(status, &error, 400, "bad_request");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn trace_pages_and_filters_the_frames_as_they_are_in_the_file() {
    let (_base, root) = fixture("trace");
    let lines: Vec<Json> = std::fs::read_to_string(root.join("trace.jsonl"))
        .unwrap()
        .lines()
        .map(|line| common::with_number_and_class(serde_json::from_str(line).unwrap()))
        .collect();
    assert!(lines.len() >= 6, "the fixture's run records a few frames");
    let server = start(&root, None).await;
    let (status, page) = get_json(&server, "/api/v1/trace?path=trace.jsonl").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["path"], "trace.jsonl");
    assert_eq!(page["total"], lines.len());
    assert_eq!(page["matched"], lines.len());
    assert_eq!(page["offset"], 0);
    assert_eq!(page["frames"].as_array().unwrap(), &lines);
    let (_, page) = get_json(&server, "/api/v1/trace?path=trace.jsonl&offset=1&limit=2").await;
    assert_eq!(page["offset"], 1);
    assert_eq!(page["frames"].as_array().unwrap(), &lines[1..3]);
    let (_, page) = get_json(
        &server,
        &format!("/api/v1/trace?path=trace.jsonl&offset={}", lines.len()),
    )
    .await;
    assert_eq!(page["frames"], serde_json::json!([]));
    // Filters, each against the frames counted here.
    let matching = |f: &dyn Fn(&Json) -> bool| -> Vec<Json> {
        lines.iter().filter(|l| f(l)).cloned().collect()
    };
    let cases: [(&str, Vec<Json>); 4] = [
        (
            "source=ServiceA",
            matching(&|l| l["sourceNode"] == "ServiceA"),
        ),
        ("type=PONG", matching(&|l| l["eventType"] == "PONG")),
        (
            "text=%22seq%22%3A2",
            matching(&|l| l["payload"].as_str().unwrap().contains("\"seq\":2")),
        ),
        (
            "source=Device1&type=PING",
            matching(&|l| l["sourceNode"] == "Device1" && l["eventType"] == "PING"),
        ),
    ];
    for (filter, want) in cases {
        assert!(
            !want.is_empty(),
            "{filter} matches something in the fixture"
        );
        let (status, page) =
            get_json(&server, &format!("/api/v1/trace?path=trace.jsonl&{filter}")).await;
        assert_eq!(status, 200, "{filter}: {page}");
        assert_eq!(page["total"], lines.len(), "{filter}");
        assert_eq!(page["matched"], want.len(), "{filter}");
        assert_eq!(page["frames"].as_array().unwrap(), &want, "{filter}");
    }
    let (status, error) = get_json(&server, "/api/v1/trace?path=bad.jsonl").await;
    assert_error(status, &error, 422, "invalid");
    assert_eq!(error["error"]["location"], "bad.jsonl:2:1");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("line 2: "),
        "{error}"
    );
    let (status, error) = get_json(&server, "/api/v1/trace?path=trace.jsonl&limit=0").await;
    assert_error(status, &error, 400, "bad_request");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn report_answers_the_file_as_it_is_and_refuses_other_json() {
    let (_base, root) = fixture("report");
    let server = start(&root, None).await;
    let (status, body) = get(&server, "/api/v1/report?path=report.json", None).await;
    assert_eq!(status, 200);
    assert_eq!(
        body,
        std::fs::read_to_string(root.join("report.json")).unwrap()
    );
    let report: Json = serde_json::from_str(&body).unwrap();
    assert_eq!(report["scenario"], "Serve fixture");
    let (status, error) = get_json(&server, "/api/v1/report?path=other.json").await;
    assert_error(status, &error, 422, "invalid");
    let (status, error) = get_json(&server, "/api/v1/report?path=notes.txt").await;
    assert_error(status, &error, 422, "invalid");
    assert_eq!(error["error"]["location"], "notes.txt:1:1");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn unknown_endpoints_and_methods() {
    let (_base, root) = fixture("unknown");
    let server = start(&root, None).await;
    for path in ["/api/v1/nothing", "/api/v2/info", "/api/", "/api"] {
        let (status, error) = get_json(&server, path).await;
        assert_error(status, &error, 404, "not_found");
    }
    let response = common::client()
        .post(format!("http://{}/api/v1/info", server.address()))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 405);
    let error: Json = serde_json::from_str(&response.text().await.unwrap()).unwrap();
    assert_eq!(error["error"]["kind"], "bad_request");
    server.stop().await.unwrap();
}
