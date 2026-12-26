// Copyright (c) 2026 the Sarita project authors

//! A request left without an answer in a live run: `NoAnswer()` holds the connection open
//! and sends nothing; a client that gives up is recorded as `CLIENT_GAVE_UP` (from the client, to the mock, with the
//! time waited, checkable with `expect delivery … where body.waitedMs …`); `CloseConnection()` ends the connection
//! at once with no HTTP answer; at the end of the run a request left open on purpose (or whose answer a fault
//! dropped) has its connection closed, other waiting requests are answered 503; nothing hangs, even for a client
//! that never gives up.

#![cfg(feature = "http")]

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use common::{environment, failures, millis, plan, port, run_serving, temp_dir, write};
use sarita_arena::run::RunOutcome;
use sarita_arena_live::ReservedPorts;

const RULES: &str = r#"
rule Hold { when request.path == "/hold" then NoAnswer(); Complete(); }
rule Close { when request.path == "/close" then CloseConnection(); Complete(); }
rule Slow { when request.path == "/slow" then Respond(200, { "late": true }, 60000); Complete(); }
rule Task { when request.path == "/task" && request.body.n == 1 then NoAnswer(); Complete(); }
rule Again { when request.path == "/task" && request.body.n != 1 then Respond(200, { "ok": true }); Complete(); }
rule Drop { when request.path == "/drop" then Respond(200, { "dropped": true }); Complete(); }"#;

/// `Device` with [`RULES`] for `ms`, with `body` as the scenario's rules. Its port and the run.
fn device(label: &str, body: &str, ms: u64) -> (u16, thread::JoinHandle<RunOutcome>) {
    let dir = temp_dir(label);
    let rules = write(&dir, "device.grl", RULES);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Service: "uut"; mock Device: "{}"; }} {body} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:1"; } mock Device { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let port = port(&reserved, "mock Device");
    (port, run_serving(plan, env, millis(ms), reserved, 1))
}

/// Sends `POST path` with `body` and reads until the connection ends or `limit` passes: what came back, how long
/// it took, and whether the limit ended it (the client gave up).
fn ask(port: u16, path: &str, body: &str, limit: Duration) -> (String, Duration, bool) {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).unwrap();
    stream.set_read_timeout(Some(limit)).unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let start = Instant::now();
    let mut answer = Vec::new();
    let gave_up = stream.read_to_end(&mut answer).is_err();
    (
        String::from_utf8_lossy(&answer).into_owned(),
        start.elapsed(),
        gave_up,
    )
}

fn frames<'a>(outcome: &'a RunOutcome, event_type: &str) -> Vec<&'a sarita_arena::trace::Frame> {
    outcome
        .frames
        .iter()
        .filter(|f| f.event_type == event_type)
        .collect()
}

#[test]
fn a_client_that_gives_up_on_an_unanswered_request_is_recorded_with_the_time_it_waited() {
    let checks = r#"rule Watch agenda "Init" { at 0ms then
        expect delivery Service -> Device: "CLIENT_GAVE_UP" where body.waitedMs >= 900 && body.waitedMs <= 1500 times 1 within 3s;
        expect delivery Service -> Device: POST "/task" times 2 within 3s; }"#;
    let (port, live) = device("gave-up", checks, 3000);
    let (first, waited, gave_up) = ask(port, "/task", r#"{"n": 1}"#, Duration::from_secs(1));
    let (second, _, _) = ask(port, "/task", r#"{"n": 2}"#, Duration::from_secs(2));
    let outcome = live.join().unwrap();
    assert!(gave_up && first.is_empty(), "{first}");
    assert!(waited >= Duration::from_millis(950), "{waited:?}");
    assert!(second.starts_with("HTTP/1.1 200"), "{second}");
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
    let gave = frames(&outcome, "CLIENT_GAVE_UP");
    assert_eq!(gave.len(), 1);
    assert_eq!(gave[0].source_node, "Service");
    let payload: serde_json::Value = serde_json::from_str(&gave[0].payload).unwrap();
    assert_eq!(payload["mock"], "Device");
    assert_eq!(payload["method"], "POST");
    assert_eq!(payload["path"], "/task");
    let ms = payload["waitedMs"].as_i64().unwrap();
    assert!((900..=1500).contains(&ms), "{ms}");
    // The same wait in the trace's clock form (`00:00:00.999` or `00:00:01.004`).
    let waited = format!("00:00:{:02}.{:03}", ms / 1000, ms % 1000);
    assert_eq!(payload["waited"], waited.as_str(), "{payload}");
    // Giving up is no failure, and the mock had no rule for it: no UNHANDLED_INPUT either.
    assert!(frames(&outcome, "UNHANDLED_INPUT").is_empty());
}

#[test]
fn close_connection_ends_the_connection_at_once_without_an_answer() {
    let (port, live) = device("close", "", 1500);
    let (answer, took, gave_up) = ask(port, "/close", "{}", Duration::from_secs(5));
    let outcome = live.join().unwrap();
    assert!(!gave_up && answer.is_empty(), "{answer}");
    assert!(took < Duration::from_millis(500), "{took:?}");
    assert!(frames(&outcome, "CLIENT_GAVE_UP").is_empty());
    let responses = frames(&outcome, "RESPONSE");
    assert_eq!(responses.len(), 1);
    assert!(responses[0].payload.contains(r#""closed":true"#));
}

#[test]
fn at_the_end_a_request_left_open_on_purpose_is_closed_and_a_slow_one_is_answered_503() {
    let body = r#"rule Lose agenda "Init" { at 0ms then chaos drop from Device rate 1 for 10s; }"#;
    let (port, live) = device("end", body, 1500);
    let started = Instant::now();
    let asks: Vec<_> = ["/hold", "/slow", "/drop"]
        .into_iter()
        .map(|path| thread::spawn(move || ask(port, path, "{}", Duration::from_secs(30))))
        .collect();
    let answers: Vec<_> = asks.into_iter().map(|a| a.join().unwrap()).collect();
    live.join().unwrap();
    // A client that never gives up (30 s) is not kept waiting past the end of the run.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    let [
        (hold, _, hold_timeout),
        (slow, _, _),
        (dropped, _, drop_timeout),
    ] = [answers[0].clone(), answers[1].clone(), answers[2].clone()];
    assert!(!hold_timeout && hold.is_empty(), "{hold}");
    assert!(!drop_timeout && dropped.is_empty(), "{dropped}");
    assert!(slow.starts_with("HTTP/1.1 503"), "{slow}");
    assert!(slow.contains("the Arena run has ended"), "{slow}");
}
