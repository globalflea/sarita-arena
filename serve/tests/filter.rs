// Copyright (c) 2026 the Sarita project authors

//! Filter expressions in serve mode: `where=` and `highlight=` on `/trace` (with the old filters, and paging over the
//! filtered frames), `n` and `class` on every frame, `/filter`, and bad expressions answered as positioned errors.

mod common;

use common::{assert_error, fixture, get_json, start, with_number_and_class};
use serde_json::{Value as Json, json};

/// The fixture's frames as `/trace` answers them.
fn frames(root: &std::path::Path) -> Vec<Json> {
    std::fs::read_to_string(root.join("trace.jsonl"))
        .unwrap()
        .lines()
        .map(|line| with_number_and_class(serde_json::from_str(line).unwrap()))
        .collect()
}

/// `where` as a query value.
fn encoded(expression: &str) -> String {
    expression
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn where_keeps_the_frames_the_expression_matches() {
    let (_base, root) = fixture("filter-where");
    let all = frames(&root);
    let server = start(&root, None).await;
    let pick =
        |f: &dyn Fn(&Json) -> bool| -> Vec<Json> { all.iter().filter(|l| f(l)).cloned().collect() };
    let payload = |l: &Json| {
        serde_json::from_str::<Json>(l["payload"].as_str().unwrap()).unwrap_or(Json::Null)
    };
    let cases: Vec<(&str, &str, Vec<Json>)> = vec![
        ("type = PING", "", pick(&|l| l["eventType"] == "PING")),
        ("payload.seq = 2", "", pick(&|l| payload(l)["seq"] == 2)),
        ("class = messages", "", pick(&|l| l["class"] == "messages")),
        (
            "type =~ /^P(I|O)NG$/ and not source = ServiceA",
            "",
            pick(&|l| {
                (l["eventType"] == "PING" || l["eventType"] == "PONG")
                    && l["sourceNode"] != "ServiceA"
            }),
        ),
        ("n <= 3", "", all[..3].to_vec()),
        (
            "payload.seq exists",
            "&source=ServiceA",
            pick(&|l| payload(l)["seq"].is_number() && l["sourceNode"] == "ServiceA"),
        ),
        (
            "time >= 100ms",
            "&type=STATUS",
            pick(&|l| l["eventType"] == "STATUS"),
        ),
    ];
    for (expression, more, want) in cases {
        assert!(
            !want.is_empty(),
            "{expression} matches something in the fixture"
        );
        let path = format!(
            "/api/v1/trace?path=trace.jsonl&where={}{more}",
            encoded(expression)
        );
        let (status, page) = get_json(&server, &path).await;
        assert_eq!(status, 200, "{expression}: {page}");
        assert_eq!(page["total"], all.len(), "{expression}");
        assert_eq!(page["matched"], want.len(), "{expression}");
        assert_eq!(page["frames"].as_array().unwrap(), &want, "{expression}");
        assert!(page.get("hits").is_none());
    }
    // Paging counts the filtered frames.
    let pings = pick(&|l| l["eventType"] == "PING" || l["eventType"] == "PONG");
    assert!(pings.len() >= 3);
    let path = format!(
        "/api/v1/trace?path=trace.jsonl&where={}&offset=1&limit=2",
        encoded("type in (PING, PONG)")
    );
    let (_, page) = get_json(&server, &path).await;
    assert_eq!(page["matched"], pings.len());
    assert_eq!(page["offset"], 1);
    assert_eq!(page["frames"].as_array().unwrap(), &pings[1..3]);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn highlight_marks_hits_without_removing_frames() {
    let (_base, root) = fixture("filter-highlight");
    let all = frames(&root);
    let server = start(&root, None).await;
    let hits: Vec<u64> = all
        .iter()
        .filter(|l| l["eventType"] == "PONG")
        .map(|l| l["n"].as_u64().unwrap())
        .collect();
    assert!(!hits.is_empty());
    let (status, page) = get_json(
        &server,
        "/api/v1/trace?path=trace.jsonl&highlight=type%3DPONG&limit=2",
    )
    .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["matched"], all.len());
    assert_eq!(page["hits"], hits.len());
    assert_eq!(page["hitNumbers"], json!(hits));
    assert_eq!(page["hitNumbersTruncated"], false);
    let returned = page["frames"].as_array().unwrap();
    assert_eq!(returned.len(), 2);
    for frame in returned {
        assert_eq!(frame["hit"], frame["eventType"] == "PONG", "{frame}");
        assert!(frame["n"].is_u64() && frame["class"].is_string(), "{frame}");
    }
    // With `where`, the hits are counted among the kept frames.
    let path = format!(
        "/api/v1/trace?path=trace.jsonl&where={}&highlight={}",
        encoded("source = Device1"),
        encoded("payload.seq = 1")
    );
    let (_, page) = get_json(&server, &path).await;
    let kept: Vec<&Json> = all
        .iter()
        .filter(|l| l["sourceNode"] == "Device1")
        .collect();
    assert_eq!(page["matched"], kept.len());
    let want: Vec<u64> = kept
        .iter()
        .filter(|l| {
            serde_json::from_str::<Json>(l["payload"].as_str().unwrap())
                .is_ok_and(|p| p["seq"] == 1)
        })
        .map(|l| l["n"].as_u64().unwrap())
        .collect();
    assert_eq!(page["hitNumbers"], json!(want));
    server.stop().await.unwrap();
}

#[tokio::test]
async fn filter_checks_an_expression_without_a_trace() {
    let (_base, root) = fixture("filter-check");
    let server = start(&root, None).await;
    let path = format!(
        "/api/v1/filter?where={}",
        encoded("SOURCE = x OR not (n>1)")
    );
    let (status, error) = get_json(&server, &path).await;
    assert_error(status, &error, 400, "bad_request");
    let path = format!(
        "/api/v1/filter?where={}",
        encoded("source = x OR not (n>1)")
    );
    let (status, answer) = get_json(&server, &path).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["normalized"], "source = \"x\" or not n > 1");
    assert_eq!(answer["ast"]["node"], "or");
    assert_eq!(answer["ast"]["children"][1]["children"][0]["field"], "n");
    let (status, error) = get_json(&server, "/api/v1/filter").await;
    assert_error(status, &error, 400, "bad_request");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_bad_expression_answers_400_with_its_position() {
    let (_base, root) = fixture("filter-bad");
    let server = start(&root, None).await;
    for (call, parameter, offset, column) in [
        ("/api/v1/filter?where=", "where", 7usize, 8usize),
        ("/api/v1/trace?path=trace.jsonl&where=", "where", 7, 8),
        (
            "/api/v1/trace?path=trace.jsonl&highlight=",
            "highlight",
            7,
            8,
        ),
    ] {
        let (status, error) = get_json(&server, &format!("{call}{}", encoded("type = "))).await;
        assert_error(status, &error, 400, "bad_request");
        let body = &error["error"];
        assert_eq!(
            body["location"],
            format!("{parameter}:1:{column}"),
            "{error}"
        );
        assert_eq!(body["position"]["offset"], offset, "{error}");
        assert_eq!(body["position"]["line"], 1);
        assert_eq!(body["position"]["column"], column);
        assert_eq!(body["position"]["parameter"], parameter);
        assert!(
            body["position"]["expected"]
                .as_str()
                .unwrap()
                .contains("a value"),
            "{error}"
        );
    }
    let (status, error) = get_json(
        &server,
        &format!("/api/v1/filter?where={}", encoded("payload =~ /a(b/")),
    )
    .await;
    assert_error(status, &error, 400, "bad_request");
    assert_eq!(error["error"]["position"]["offset"], 13, "{error}");
    server.stop().await.unwrap();
}

#[tokio::test]
async fn class_counts_cover_the_whole_trace_whatever_the_filter() {
    let (_base, root) = fixture("filter-counts");
    let all = frames(&root);
    let mut want = serde_json::Map::new();
    for class in [
        "messages",
        "faults",
        "lifecycle",
        "rules",
        "checks",
        "actions",
        "internal",
    ] {
        let count = all.iter().filter(|f| f["class"] == class).count();
        want.insert(class.into(), json!(count));
    }
    // The scenario's own message types (`PING`, `PONG`, `STATUS`) are messages.
    let pings = all.iter().filter(|f| f["eventType"] == "PING").count();
    assert!(pings > 0 && want["messages"].as_u64().unwrap() >= pings as u64);
    let server = start(&root, None).await;
    for query in [
        "",
        "&where=type%3DPONG",
        "&highlight=class%3Dmessages&limit=1&offset=2",
    ] {
        let (status, page) =
            get_json(&server, &format!("/api/v1/trace?path=trace.jsonl{query}")).await;
        assert_eq!(status, 200, "{page}");
        assert_eq!(page["classCounts"], Json::Object(want.clone()), "{query}");
    }
    let (status, error) = get_json(
        &server,
        &format!(
            "/api/v1/trace?path=trace.jsonl&where={}",
            encoded("class = other")
        ),
    )
    .await;
    assert_error(status, &error, 400, "bad_request");
    assert_eq!(error["error"]["position"]["offset"], 8, "{error}");
    server.stop().await.unwrap();
}
