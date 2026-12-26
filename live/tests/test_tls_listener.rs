// Copyright (c) 2026 the Sarita project authors

//! HTTPS on a mock's listener: served with the environment's certificate; with
//! `clientCa`, a client certificate is asked for and checked, and the mock sees `request.tls`; a client presenting
//! none is served (`present: false`) unless `clientCertificate: required`; a failed handshake is a `LIVE_ERROR` from
//! the listener's node naming the cause, once per client address and cause. Certificates are made at test time.

#![cfg(feature = "http")]

#[path = "common/certs.rs"]
mod certs;
mod common;

use std::path::Path;
use std::thread;
use std::time::Duration;

use certs::{Authority, Leaf, client};
use common::{environment, millis, plan, port, run, temp_dir, write};
use sarita_arena::run::RunOutcome;
use sarita_arena_live::ReservedPorts;
use serde_json::Value;

/// A `Device` mock answering every request with `{ "tls": request.tls }`, on HTTPS with `tls_extra` in its block,
/// for 2.5 s. Returns its port and the run.
fn device(dir: &Path, tls_extra: &str) -> (u16, thread::JoinHandle<RunOutcome>) {
    let rules = write(
        dir,
        "device.grl",
        r#"rule Any { when request.method == "GET" || request.method == "POST" then Respond(200, { "tls": request.tls }); Complete(); }"#,
    );
    let plan = plan(
        dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Service: "uut"; mock Device: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        dir,
        &format!(
            r#"environment "t" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; }}
    mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ cert: "server.pem"; key: "server.key"; {tls_extra} }} }} }}"#
        ),
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let port = port(&reserved, "mock Device");
    let live = thread::spawn(move || run(&plan, &env, millis(2500), &reserved));
    thread::sleep(Duration::from_millis(300));
    (port, live)
}

/// Server and client certificates under one authority, written to `dir`; and a second, unrelated authority.
fn certificates(dir: &Path) -> (Authority, Leaf, Authority) {
    let ca = Authority::new("Test authority");
    ca.write(dir, "ca.pem");
    ca.leaf(&["127.0.0.1", "localhost"], false)
        .write(dir, "server");
    let client_leaf = ca.leaf(&["client"], false);
    let other = Authority::new("Other authority");
    (ca, client_leaf, other)
}

async fn get(client: &reqwest::Client, port: u16) -> Result<Value, String> {
    let response = client
        .get(format!("https://127.0.0.1:{port}/x"))
        .send()
        .await
        .map_err(|e| format!("{e:?}"))?;
    let text = response.text().await.map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn errors(outcome: &RunOutcome) -> Vec<String> {
    outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "LIVE_ERROR")
        .map(|f| format!("{}: {}", f.source_node, f.payload))
        .collect()
}

#[test]
fn a_tls_listener_serves_https_and_tells_the_mock_about_an_optional_client_certificate() {
    let dir = temp_dir("tls-optional");
    let (ca, client_leaf, _) = certificates(&dir);
    let (port, live) = device(&dir, r#"clientCa: "ca.pem";"#);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (with, without, plain) = runtime.block_on(async {
        let with = get(&client(&ca.pem, Some(&client_leaf)), port).await;
        let without = get(&client(&ca.pem, None), port).await;
        let plain = reqwest::get(format!("http://127.0.0.1:{port}/x")).await;
        (with, without, plain.is_ok())
    });
    let outcome = live.join().unwrap();
    let with = with.unwrap();
    assert_eq!(with["tls"]["clientCertificate"]["present"], true);
    assert_eq!(
        with["tls"]["clientCertificate"]["fingerprint"],
        client_leaf.fingerprint()
    );
    let without = without.unwrap();
    assert_eq!(
        without["tls"],
        serde_json::json!({ "clientCertificate": { "present": false, "fingerprint": null } })
    );
    // Plain HTTP to a TLS listener is no HTTP answer, and a protocol error for the listener (said once).
    assert!(!plain);
    let errors = errors(&outcome);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].starts_with("Device: the TLS handshake of a client at 127.0.0.1"),
        "{errors:?}"
    );
    assert!(errors[0].contains("protocol error"), "{errors:?}");
}

#[test]
fn a_required_client_certificate_refuses_a_client_without_one_and_one_from_another_authority() {
    let dir = temp_dir("tls-required");
    let (ca, client_leaf, other) = certificates(&dir);
    let stranger = other.leaf(&["client"], false);
    let (port, live) = device(&dir, r#"clientCa: "ca.pem"; clientCertificate: required;"#);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (good, none, wrong, again) = runtime.block_on(async {
        (
            get(&client(&ca.pem, Some(&client_leaf)), port).await,
            get(&client(&ca.pem, None), port).await,
            get(&client(&ca.pem, Some(&stranger)), port).await,
            get(&client(&ca.pem, None), port).await,
        )
    });
    let outcome = live.join().unwrap();
    assert_eq!(good.unwrap()["tls"]["clientCertificate"]["present"], true);
    assert!(none.is_err() && wrong.is_err() && again.is_err());
    let errors = errors(&outcome);
    // One error per cause: the second client without a certificate is not reported again.
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(
        errors[0].contains("no client certificate (this side requires one)"),
        "{errors:?}"
    );
    assert!(errors[1].contains("unknown authority"), "{errors:?}");
}

#[test]
fn a_client_that_distrusts_the_listener_is_reported_with_the_cause() {
    let dir = temp_dir("tls-distrust");
    let (_, _, other) = certificates(&dir);
    let (port, live) = device(&dir, "");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let refused = runtime.block_on(get(&client(&other.pem, None), port));
    let outcome = live.join().unwrap();
    assert!(refused.unwrap_err().contains("UnknownIssuer"));
    let errors = errors(&outcome);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("unknown authority (the peer does not trust this side's certificate)"),
        "{errors:?}"
    );
}

#[test]
fn the_url_of_a_tls_listener_is_https() {
    let dir = temp_dir("tls-url");
    certificates(&dir);
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:1"; env { DEVICE: "${Device.url}"; } }
    mock Device { protocol: "http"; listen: "127.0.0.1:4999"; tls { cert: "server.pem"; key: "server.key"; } } }"#,
    );
    let specs =
        sarita_arena_live::env::resolve_uuts(&env, &Default::default(), &Default::default())
            .unwrap();
    assert_eq!(specs[0].env["DEVICE"], "https://127.0.0.1:4999");
}
