// Copyright (c) 2026 the Sarita project authors

//! The integration tests' fixture (a root folder of every kind of file, the trace and report made by running a
//! scenario with the tool's own library) and their HTTP helpers.

#![allow(dead_code)]

pub mod sources;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use sarita_arena::lang::{Duration, ImportResolver};
use sarita_arena::plan::compile;
use sarita_arena::run::{RunOptions, Runner, Xoshiro256StarStar};
use sarita_arena::trace::json_lines;
use sarita_arena_serve::{ServeConfig, Server};
use serde_json::Value as Json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The fixture's scenario: a device pings a service, which answers each ping.
pub const SCENARIO: &str = r#"scenario "Serve fixture" {
    topology {
        node Device1: "device";
        node ServiceA: "service";
        link Device1 <-> ServiceA [latency: 10ms];
    }
    rule Ping {
        at 100ms then
            emit Device1 -> ServiceA: "PING" payload { "seq": 1 };
            emit Device1 -> ServiceA: "PING" payload { "seq": 2 };
            emit Device1 -> ServiceA: "STATUS" payload { "state": "ready" };
    }
    rule Answer {
        when Event.Type == "PING" then
            emit ServiceA -> Device1: "PONG" payload { "seq": Event.Data.seq };
    }
}
"#;

/// A fresh `<tmp>/arena-serve-<name>-<pid>/` with `outside.txt` and `root/` holding a scenario
/// (`Scenarios/s.arena`), an environment, a suite, a mock, the scenario's trace and report, and files every refusal
/// needs. Returns the base folder and the root.
pub fn fixture(name: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("arena-serve-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("root");
    for dir in ["Scenarios", "target", "node_modules", ".git"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(base.join("outside.txt"), "outside").unwrap();
    std::fs::write(root.join("Scenarios/s.arena"), SCENARIO).unwrap();
    std::fs::write(
        root.join("env.arena"),
        "// an environment\nenvironment \"e\" { }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("suite.arena"),
        "suite \"S\" { scenarios: \"Scenarios/s.arena\"; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("rules.grl"),
        "rule Answer \"answers\" { when true then Retract(\"x\"); }\n",
    )
    .unwrap();
    std::fs::write(root.join("notes.txt"), "plain text\n").unwrap();
    std::fs::write(root.join(".hidden"), "hidden").unwrap();
    std::fs::write(root.join("binary.bin"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::write(root.join("big.txt"), vec![b'x'; 2 * 1024 * 1024 + 1]).unwrap();
    std::fs::write(root.join("other.json"), r#"{"count": 1}"#).unwrap();
    let (trace, report) = run_scenario(&root.join("Scenarios/s.arena"));
    std::fs::write(root.join("trace.jsonl"), &trace).unwrap();
    std::fs::write(root.join("report.json"), report).unwrap();
    let first = trace.split('\n').next().unwrap();
    std::fs::write(root.join("bad.jsonl"), format!("{first}\n{{\"id\": 3}}\n")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(base.join("outside.txt"), root.join("out.txt")).unwrap();
        std::os::unix::fs::symlink(root.join("notes.txt"), root.join("in.txt")).unwrap();
    }
    (base, root)
}

/// The trace (JSON Lines) and the report (`--report json` text) of a run of `file`, seed 42.
fn run_scenario(file: &Path) -> (String, String) {
    let folder = file.parent().unwrap().to_path_buf();
    let scenario = ImportResolver::new(vec![folder])
        .resolve_file(file)
        .unwrap();
    let plan = compile(&scenario).unwrap();
    let options = RunOptions {
        seed: 42,
        max_duration: Duration::parse_text("5s", true).unwrap().to_virtual_time(),
        ..RunOptions::default()
    };
    let outcome = Runner::new(&plan, options)
        .run(&mut Xoshiro256StarStar::new(42))
        .unwrap();
    (json_lines(&outcome.frames), outcome.report.to_json_text())
}

/// A frame of the file as `/trace` answers it: with its number `n` (its `sequenceID`) and its `class`.
pub fn with_number_and_class(mut frame: Json) -> Json {
    let n = frame["sequenceID"].clone();
    let class = sarita_arena::trace::class_of(frame["eventType"].as_str().unwrap()).as_str();
    let object = frame.as_object_mut().unwrap();
    object.insert("n".into(), n);
    object.insert("class".into(), class.into());
    frame
}

/// A configuration on `127.0.0.1:0` serving `root`.
pub fn config(root: &Path, token: Option<&str>) -> ServeConfig {
    ServeConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
        root: root.to_path_buf(),
        token: token.map(str::to_owned),
        no_token: false,
        name: "sarita-arena-runner".into(),
        version: "0.0.0-test".into(),
        features: vec!["serve".into()],
    }
}

/// A server on a free loopback port.
pub async fn start(root: &Path, token: Option<&str>) -> Server {
    Server::start(config(root, token)).await.unwrap()
}

/// A client that never uses a proxy.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// `GET` of `path_and_query` (such as `/api/v1/info`): the status and the body.
pub async fn get(server: &Server, path_and_query: &str, token: Option<&str>) -> (u16, String) {
    let mut request = client().get(format!("http://{}{path_and_query}", server.address()));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.unwrap();
    let status = response.status().as_u16();
    (status, response.text().await.unwrap())
}

/// `GET` answering JSON: the status and the body parsed.
pub async fn get_json(server: &Server, path_and_query: &str) -> (u16, Json) {
    let (status, body) = get(server, path_and_query, None).await;
    let json =
        serde_json::from_str(&body).unwrap_or_else(|e| panic!("{path_and_query}: {e}: {body}"));
    (status, json)
}

/// Asserts an error answer: `status`, the error shape and `kind`.
pub fn assert_error(status: u16, body: &Json, want_status: u16, kind: &str) {
    assert_eq!(status, want_status, "{body}");
    let error = &body["error"];
    assert_eq!(error["kind"], kind, "{body}");
    assert!(
        error["message"].as_str().is_some_and(|m| !m.is_empty()),
        "{body}"
    );
    assert!(
        error["location"].is_null() || error["location"].is_string(),
        "{body}"
    );
    assert_eq!(body.as_object().unwrap().len(), 1, "{body}");
}

/// A raw HTTP/1.1 exchange (`request` sent as it is; the connection closed by the server or after the answer).
pub async fn raw(address: SocketAddr, request: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        stream.read_to_end(&mut answer),
    )
    .await;
    assert!(read.is_ok(), "no answer within 5 s to {request:?}");
    String::from_utf8_lossy(&answer).into_owned()
}
