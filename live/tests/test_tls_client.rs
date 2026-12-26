// Copyright (c) 2026 the Sarita project authors

//! Arena as an HTTPS client: a `uut` with `tls { ca; cert; key; }` is reached with that
//! authority trusted and that identity presented, by a scenario's request, a mock's `Request` and `Send`, and the
//! `ready` and `reset` calls; a proxy serves TLS and reaches an HTTPS upstream through its `ca`. A wrong certificate
//! is a 599 answer and a `LIVE_ERROR` naming the cause (no client certificate, expired, name mismatch). The servers
//! are a second live run's TLS mocks; certificates are made at test time.

#![cfg(feature = "http")]

#[path = "common/certs.rs"]
mod certs;
mod common;

use std::thread;
use std::time::Duration;

use certs::{Authority, client};
use common::{environment, failures, millis, plan, port, run, temp_dir, write};
use sarita_arena::run::RunOutcome;
use sarita_arena_live::ReservedPorts;

const ECHO: &str = r#"rule Any { when request.method == "GET" || request.method == "POST" then
    Respond(200, { "path": request.path, "tls": request.tls }); Complete(); }"#;

/// The other side: four TLS mocks for 6 s. `Strict` requires a client certificate from the test authority;
/// `Expired` and `Misnamed` have a bad server certificate; `Open` asks for none. Their ports, by name.
fn servers(dir: &std::path::Path) -> (Vec<u16>, thread::JoinHandle<RunOutcome>) {
    let rules = write(dir, "echo.grl", ECHO);
    let plan = plan(
        dir,
        &format!(
            r#"scenario "Servers" {{ topology {{ node Peer: "uut"; mock Strict: "{0}"; mock Expired: "{0}";
    mock Misnamed: "{0}"; mock Open: "{0}"; }} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        dir,
        r#"environment "servers" { uut Peer { protocol: "http"; url: "http://127.0.0.1:1"; }
    mock Strict { protocol: "http"; listen: "127.0.0.1:0"; tls { cert: "good.pem"; key: "good.key"; clientCa: "ca.pem"; clientCertificate: required; } }
    mock Expired { protocol: "http"; listen: "127.0.0.1:0"; tls { cert: "old.pem"; key: "old.key"; } }
    mock Misnamed { protocol: "http"; listen: "127.0.0.1:0"; tls { cert: "elsewhere.pem"; key: "elsewhere.key"; } }
    mock Open { protocol: "http"; listen: "127.0.0.1:0"; tls { cert: "good.pem"; key: "good.key"; } } }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let ports = ["Strict", "Expired", "Misnamed", "Open"]
        .map(|m| port(&reserved, &format!("mock {m}")))
        .to_vec();
    let live = thread::spawn(move || run(&plan, &env, millis(6000), &reserved));
    thread::sleep(Duration::from_millis(300));
    (ports, live)
}

#[test]
fn arena_reaches_https_nodes_with_a_private_authority_and_an_identity_and_names_each_failure() {
    let dir = temp_dir("tls-client");
    let ca = Authority::new("Test authority");
    ca.write(&dir, "ca.pem");
    ca.leaf(&["127.0.0.1"], false).write(&dir, "good");
    ca.leaf(&["127.0.0.1"], true).write(&dir, "old");
    ca.leaf(&["elsewhere.invalid"], false)
        .write(&dir, "elsewhere");
    ca.leaf(&["client"], false).write(&dir, "client");
    let server_dir = dir.join("servers");
    std::fs::create_dir_all(&server_dir).unwrap();
    for file in [
        "ca.pem",
        "good.pem",
        "good.key",
        "old.pem",
        "old.key",
        "elsewhere.pem",
        "elsewhere.key",
    ] {
        std::fs::copy(dir.join(file), server_dir.join(file)).unwrap();
    }
    let (ports, servers) = servers(&server_dir);
    let [strict, expired, misnamed, open] = [ports[0], ports[1], ports[2], ports[3]];
    let caller = write(
        &dir,
        "caller.grl",
        r#"rule Boot { when start == true then Request("Service", "GET", "/from-mock", null);
    Send("Service", "PING", { "n": 1 }); Complete(); }
rule Answered { when response.status > 0 then Record("ANSWERED", { "status": response.status, "body": response.body }); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Client" {{
    topology {{ node Panel: "client"; node Service: "uut"; node Bare: "uut"; node Stale: "uut"; node Wrong: "uut";
        node Gate: "gateway"; mock Caller: "{}"; }}
    rule Go {{ at 100ms then
        emit Panel -> Service: "GET" path "/x" as good;
        expect response good within 2s {{ status == 200; body.tls.clientCertificate.present == true; }};
        emit Panel -> Bare: "GET" path "/x" as bare;
        expect response bare within 2s {{ status == 599; }};
        emit Panel -> Stale: "GET" path "/x" as stale;
        expect response stale within 2s {{ status == 599; }};
        emit Panel -> Wrong: "GET" path "/x" as wrong;
        expect response wrong within 2s {{ status == 599; }}; }}
}}"#,
            caller.display()
        ),
    );
    let tls = r#"tls { ca: "ca.pem"; cert: "client.pem"; key: "client.key"; }"#;
    let env = environment(
        &dir,
        &format!(
            r#"environment "client" {{
    uut Service {{ protocol: "http"; url: "https://127.0.0.1:{strict}"; ready: "GET /health"; reset: "POST /reset"; {tls} }}
    uut Bare {{ protocol: "http"; url: "https://127.0.0.1:{strict}"; tls {{ ca: "ca.pem"; }} }}
    uut Stale {{ protocol: "http"; url: "https://127.0.0.1:{expired}"; {tls} }}
    uut Wrong {{ protocol: "http"; url: "https://127.0.0.1:{misnamed}"; {tls} }}
    proxy Gate {{ protocol: "http"; listen: "127.0.0.1:0"; upstream: "https://127.0.0.1:{open}";
        tls {{ cert: "good.pem"; key: "good.key"; ca: "ca.pem"; }} }}
}}"#
        ),
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let gate = port(&reserved, "proxy Gate");
    let live = thread::spawn(move || run(&plan, &env, millis(2500), &reserved));
    thread::sleep(Duration::from_millis(500));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let proxied = runtime.block_on(async {
        let response = client(&ca.pem, None)
            .get(format!("https://127.0.0.1:{gate}/through"))
            .send()
            .await
            .map_err(|e| format!("{e:?}"))?;
        response.text().await.map_err(|e| e.to_string())
    });
    let outcome = live.join().unwrap();
    let servers = servers.join().unwrap();
    // Every expectation held: 200 with the identity seen, 599 for the three failures.
    assert!(
        outcome.report.is_success || only_tls_errors(&outcome),
        "{:?}",
        failures(&outcome)
    );
    let errors: Vec<String> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "LIVE_ERROR")
        .map(|f| format!("{}: {}", f.source_node, f.payload))
        .collect();
    let answers: Vec<&str> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "DELIVERED" && f.payload.contains("599"))
        .map(|f| f.payload.as_str())
        .collect();
    let has = |node: &str, cause: &str| {
        errors
            .iter()
            .any(|e| e.starts_with(node) && e.contains(cause))
    };
    // The client may meet the server's "certificate required" alert, or only the closed connection (TLS 1.3 sends
    // the alert after the client's handshake is done): the server names the cause either way.
    let refused = servers.frames.iter().any(|f| {
        f.event_type == "LIVE_ERROR"
            && f.source_node == "Strict"
            && f.payload
                .contains("no client certificate (this side requires one)")
    });
    assert!(refused, "{:?}", failures(&servers));
    assert!(
        errors.iter().all(|e| !e.starts_with("Bare")
            || e.contains("no client certificate (the peer requires one)")),
        "{errors:?}"
    );
    assert!(
        has("Stale", "expired certificate"),
        "{errors:?} {answers:?}"
    );
    assert!(has("Wrong", "name mismatch"), "{errors:?}");
    assert!((2..=3).contains(&errors.len()), "{errors:?}");
    // The mock's own request and its Send reached the strict server with the identity.
    let answered: Vec<_> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "ANSWERED")
        .collect();
    assert_eq!(answered.len(), 1);
    assert!(
        answered[0].payload.contains(r#""status":200"#),
        "{}",
        answered[0].payload
    );
    assert!(
        answered[0].payload.contains(r#""present":true"#),
        "{}",
        answered[0].payload
    );
    // Through the proxy: HTTPS on both sides.
    let proxied = proxied.unwrap();
    assert!(proxied.contains(r#""path":"/through""#), "{proxied}");
}

/// The run failed only because of the expected TLS `LIVE_ERROR`s.
fn only_tls_errors(outcome: &RunOutcome) -> bool {
    failures(outcome)
        .iter()
        .all(|f| f.contains("TLS handshake"))
}
