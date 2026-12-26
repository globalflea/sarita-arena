// Copyright (c) 2026 the Sarita project authors

//! Large payloads: `/trace` cuts them to a preview (`truncated`, `payloadSize`) while its filters see the whole
//! frame, and `/frame` answers one frame whole.

mod common;

use common::{assert_error, fixture, get_json, start};
use sarita_arena::VirtualTime;
use sarita_arena::trace::{Frame, json_lines};
use serde_json::{Value as Json, json};

/// The documented limit: 16 KiB of payload text.
const LIMIT: usize = 16 * 1024;

/// Writes `large.jsonl`: a small payload, one of exactly the limit, a large one whose last member is `"last":"end"`,
/// and a text whose limit falls inside a two-byte character. Returns the payloads.
fn large_trace(root: &std::path::Path) -> Vec<String> {
    let payloads = vec![
        r#"{"item":1}"#.to_owned(),
        "x".repeat(LIMIT),
        format!(r#"{{"filler":"{}","last":"end"}}"#, "y".repeat(3 * LIMIT)),
        format!("x{}", "\u{e9}".repeat(LIMIT)),
    ];
    let frames: Vec<Frame> = payloads
        .iter()
        .zip(1u64..)
        .map(|(payload, n)| Frame::new(n, VirtualTime::default(), "Device1", "STATUS", payload))
        .collect();
    std::fs::write(root.join("large.jsonl"), json_lines(&frames)).unwrap();
    payloads
}

#[tokio::test]
async fn a_page_cuts_large_payloads_and_says_their_whole_size() {
    let (_base, root) = fixture("frame-page");
    let payloads = large_trace(&root);
    let server = start(&root, None).await;
    let (status, page) = get_json(&server, "/api/v1/trace?path=large.jsonl").await;
    assert_eq!(status, 200, "{page}");
    let frames = page["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 4);
    for (frame, payload) in frames.iter().zip(&payloads).take(2) {
        assert_eq!(frame["payload"], json!(payload));
        assert!(frame.get("truncated").is_none() && frame.get("payloadSize").is_none());
    }
    // The last one is cut one byte earlier: a character is never split.
    for (index, kept) in [(2usize, LIMIT), (3, LIMIT - 1)] {
        let (frame, payload) = (&frames[index], &payloads[index]);
        assert_eq!(frame["payload"].as_str().unwrap(), &payload[..kept]);
        assert_eq!(frame["truncated"], true);
        assert_eq!(frame["payloadSize"], payload.len());
    }
    server.stop().await.unwrap();
}

#[tokio::test]
async fn filters_see_the_whole_payload_not_the_preview() {
    let (_base, root) = fixture("frame-filter");
    large_trace(&root);
    let server = start(&root, None).await;
    for condition in ["payload.last%3Dend", "payload+contains+%22last%22"] {
        let (_, page) = get_json(
            &server,
            &format!("/api/v1/trace?path=large.jsonl&where={condition}"),
        )
        .await;
        assert_eq!(page["matched"], 1, "{condition}");
        assert_eq!(page["frames"][0]["n"], 3);
        assert_eq!(page["frames"][0]["truncated"], true);
        let (_, page) = get_json(
            &server,
            &format!("/api/v1/trace?path=large.jsonl&highlight={condition}"),
        )
        .await;
        assert_eq!(page["hitNumbers"], json!([3]), "{condition}");
        assert_eq!(page["frames"][2]["hit"], true);
    }
    server.stop().await.unwrap();
}

#[tokio::test]
async fn frame_answers_one_whole_frame() {
    let (_base, root) = fixture("frame-one");
    let payloads = large_trace(&root);
    let server = start(&root, None).await;
    let (status, answer) = get_json(&server, "/api/v1/frame?path=large.jsonl&n=3").await;
    assert_eq!(status, 200);
    assert_eq!(answer["path"], "large.jsonl");
    let lines = std::fs::read_to_string(root.join("large.jsonl")).unwrap();
    let line: Json = serde_json::from_str(lines.lines().nth(2).unwrap()).unwrap();
    assert_eq!(answer["frame"], common::with_number_and_class(line));
    assert_eq!(answer["frame"]["payload"], json!(payloads[2]));
    server.stop().await.unwrap();
}

/// `bytes`, `origin` and `notes` are members of a delivery's payload: a page and `/frame` answer them as they are in
/// the file, filters see them, and in a page they are under the same limit as the rest of the payload.
#[tokio::test]
async fn bytes_origin_and_notes_reach_the_client() {
    let (_base, root) = fixture("frame-evidence");
    let delivery = |hex: &str, x: &str| {
        json!({
            "bytes": { "hex": hex, "length": 5000 },
            "from": "Device1",
            "notes": [{ "bit": 0, "byte": 0, "field": "_", "text": "a spare is not zero: 3" }],
            "origin": { "address": "127.0.0.1", "connection": 2, "port": 50123, "transport": "tcp" },
            "payload": { "x": x },
            "type": "M",
        })
    };
    let bodies = [
        delivery("3107", "7"),
        delivery(&"ab".repeat(4096), &"y".repeat(LIMIT)),
    ];
    let frames: Vec<Frame> = bodies
        .iter()
        .zip(1u64..)
        .map(|(body, n)| {
            let time = VirtualTime::default();
            Frame::new(n, time, "Arena", "DELIVERED", body.to_string())
        })
        .collect();
    std::fs::write(root.join("evidence.jsonl"), json_lines(&frames)).unwrap();
    let server = start(&root, None).await;
    let (_, page) = get_json(&server, "/api/v1/trace?path=evidence.jsonl").await;
    let small = page["frames"][0]["payload"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Json>(small).unwrap(), bodies[0]);
    assert_eq!(page["frames"][1]["truncated"], true);
    assert_eq!(page["frames"][1]["payload"].as_str().unwrap().len(), LIMIT);
    for (body, n) in bodies.iter().zip(1..) {
        let path = format!("/api/v1/frame?path=evidence.jsonl&n={n}");
        let (_, answer) = get_json(&server, &path).await;
        let whole = answer["frame"]["payload"].as_str().unwrap();
        assert_eq!(serde_json::from_str::<Json>(whole).unwrap(), *body);
    }
    for (condition, hits) in [
        ("payload.origin.connection%3D2", 2),
        ("payload.bytes.hex+contains+%2210%22", 1),
        ("payload.notes%5B0%5D.byte%3D0", 2),
    ] {
        let path = format!("/api/v1/trace?path=evidence.jsonl&where={condition}");
        let (_, page) = get_json(&server, &path).await;
        assert_eq!(page["matched"], hits, "{condition}");
    }
    server.stop().await.unwrap();
}

#[tokio::test]
async fn frame_refuses_what_it_cannot_answer() {
    let (_base, root) = fixture("frame-refusals");
    large_trace(&root);
    let server = start(&root, None).await;
    for (query, status, kind) in [
        ("path=large.jsonl&n=99", 404, "not_found"),
        ("path=missing.jsonl&n=1", 404, "not_found"),
        ("path=large.jsonl", 400, "bad_request"),
        ("path=large.jsonl&n=x", 400, "bad_request"),
        ("n=1", 400, "bad_request"),
        ("path=..%2Foutside.txt&n=1", 403, "forbidden"),
        ("path=bad.jsonl&n=1", 422, "invalid"),
    ] {
        let (answered, error) = get_json(&server, &format!("/api/v1/frame?{query}")).await;
        assert_error(answered, &error, status, kind);
    }
    server.stop().await.unwrap();
}

/// The conditions `web/src/lib/trace/expr.test.ts` expects from the interface for picked values, each evaluated
/// against a payload that has the value.
#[tokio::test]
async fn conditions_the_interface_builds_hold_for_the_frame_they_came_from() {
    let (_base, root) = fixture("frame-picked");
    let cases = [
        (r#"{"state":"ready"}"#, r#"payload.state = "ready""#),
        (r#"{"items":[{"id":7}]}"#, "payload.items[0].id = 7"),
        (
            r#"{"odd key":{"and":true}}"#,
            r#"payload["odd key"].and = true"#,
        ),
        (
            r#"{"a.b":{"x\"y\\z":null}}"#,
            r#"payload["a.b"]["x\"y\\z"] = null"#,
        ),
        (r#"{"":{"*":false}}"#, r#"payload[""]["*"] = false"#),
        (r#"[0,0,{"été":1}]"#, r#"payload[2]["été"] = 1"#),
        (r#"{"3":1}"#, "payload.3 = 1"),
        (r#"{"a":"5"}"#, r#"payload.a = "5""#),
        (r#"{"a":""}"#, r#"payload.a = """#),
        (
            r#"{"a":"say \"hi\"\\\n"}"#,
            r#"payload.a = "say \"hi\"\\\n""#,
        ),
        (r#"{"a":-1.5}"#, "payload.a = -1.5"),
        (
            r#"{"a":12345678901234567890}"#,
            "payload.a = 12345678901234567890",
        ),
        (r#"{"a":1.5e-3}"#, "payload.a = 0.0015"),
        (r#"{"a":1e21}"#, "payload.a = 1000000000000000000000"),
        (r#"{"a":[]}"#, "payload.a exists"),
    ];
    let frames: Vec<Frame> = cases
        .iter()
        .zip(1u64..)
        .map(|((payload, _), n)| {
            Frame::new(n, VirtualTime::default(), "Device1", "STATUS", *payload)
        })
        .collect();
    std::fs::write(root.join("picked.jsonl"), json_lines(&frames)).unwrap();
    let server = start(&root, None).await;
    for ((_, condition), n) in cases.iter().zip(1u64..) {
        let encoded: String = condition.bytes().map(|b| format!("%{b:02X}")).collect();
        let path = format!("/api/v1/trace?path=picked.jsonl&highlight={encoded}");
        let (status, page) = get_json(&server, &path).await;
        assert_eq!(status, 200, "{condition}: {page}");
        let hits = page["hitNumbers"].as_array().unwrap();
        assert!(hits.contains(&json!(n)), "{condition}: {hits:?}");
    }
    server.stop().await.unwrap();
}
