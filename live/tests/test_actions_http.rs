// Copyright (c) 2026 the Sarita project authors

//! A scenario's `http` actions against real servers, over HTTP and over HTTPS with a
//! private authority (the `uut`'s own client when the URL is that `uut`'s; public authorities otherwise), and a named
//! delivery compared with a later one in a live run with a real client that retries. The servers are a second live
//! run's mocks, which also name the request that came over TLS and read its `tls` and `path`; certificates are made
//! at test time.

#![cfg(feature = "http")]

#[path = "common/certs.rs"]
mod certs;
mod common;

use std::thread;
use std::time::Duration;

use certs::Authority;
use common::{environment, failures, millis, node_available, plan, port, run, temp_dir, write};
use sarita_arena_live::ReservedPorts;

const ECHO: &str = r#"rule Any { when request.method == "GET" || request.method == "POST" then
    Respond(200, { "path": request.path, "tls": request.tls, "body": request.body }); Complete(); }"#;

#[test]
fn http_actions_reach_a_plain_and_an_https_service_and_a_url_of_no_uut_uses_public_authorities() {
    let dir = temp_dir("action-http");
    let ca = Authority::new("Test authority");
    ca.write(&dir, "ca.pem");
    let servers = dir.join("servers");
    std::fs::create_dir_all(&servers).unwrap();
    ca.leaf(&["127.0.0.1", "localhost"], false)
        .write(&servers, "good");
    let rules = write(&servers, "echo.grl", ECHO);
    let server_plan = plan(
        &servers,
        &format!(
            r#"scenario "Servers" {{ topology {{ node Peer: "uut"; mock Open: "{0}"; mock Secure: "{0}"; }}
    rule Watch {{ at 0ms then expect delivery * -> Secure: "GET" "/x" as seen within 4s; }}
    rule Check {{ at 4s then require that seen.tls.clientCertificate.present == false && seen["path"] == "/x"
        && seen.method == "GET"; }} }}"#,
            rules.display()
        ),
    );
    let server_env = environment(
        &servers,
        r#"environment "servers" { uut Peer { protocol: "http"; url: "http://127.0.0.1:1"; }
    mock Open { protocol: "http"; listen: "127.0.0.1:0"; }
    mock Secure { protocol: "http"; listen: "127.0.0.1:0"; tls { cert: "good.pem"; key: "good.key"; } } }"#,
    );
    let reserved = ReservedPorts::reserve(&server_env).unwrap();
    let (open, secure) = (port(&reserved, "mock Open"), port(&reserved, "mock Secure"));
    let live = thread::spawn(move || run(&server_plan, &server_env, millis(5000), &reserved));
    thread::sleep(Duration::from_millis(400));
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Calls" {{
    topology {{ node Plain: "service"; node Safe: "service"; }}
    rule Call {{ at 200ms then
        http POST "${{Plain.url}}/task" headers {{ "x-try": "1" }} payload {{ "id": 5 }} timeout 2s as plain;
        http GET "${{Safe.url}}/x" timeout 2s as safe;
        http GET "https://localhost:{secure}/y" timeout 2s as public; }}
    rule Check {{ at 2500ms then require that plain.status == 200 && plain.body["path"] == "/task" && plain.body.body.id == 5 && plain.message == plain.body
        && plain["headers"]["content-type"] == "application/json"
        && safe.status == 200 && safe.body.tls.clientCertificate.present == false
        && public.status == 599 && public.body.error contains "unknown authority"; }}
}}"#
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "calls" {{
    uut Plain {{ protocol: "http"; url: "http://127.0.0.1:{open}"; }}
    uut Safe {{ protocol: "http"; url: "https://127.0.0.1:{secure}"; tls {{ ca: "ca.pem"; }} }}
}}"#
        ),
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let outcome = run(&plan, &env, millis(3000), &reserved);
    let _ = live.join().unwrap();
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        failures(&outcome)
    );
    let done: Vec<&str> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "ACTION_DONE")
        .map(|f| f.payload.as_str())
        .collect();
    assert_eq!(done.len(), 3, "{done:?}");
    assert!(
        done.iter()
            .any(|p| p.contains(r#""name":"public""#) && p.contains(r#""status":599"#))
    );
}

/// Posts `{ id, attempt }` to the panel and tries again (up to 3 attempts) while the answer is not 200.
const CLIENT: &str = r#"const url = process.env.PANEL_URL + "/task";
const id = "t-" + process.pid;
async function attempt(n) {
  try {
    const r = await fetch(url, { method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ id, attempt: n }), signal: AbortSignal.timeout(1000) });
    return r.status;
  } catch (e) { return 0; }
}
(async () => {
  for (let n = 1; n <= 3; n++) { if ((await attempt(n)) === 200) break; await new Promise(r => setTimeout(r, 200)); }
  setInterval(() => {}, 1000);
})();
"#;

#[test]
fn a_named_delivery_is_compared_with_the_retry_of_a_real_client() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let dir = temp_dir("action-retry");
    write(&dir, "client.mjs", CLIENT);
    let panel = write(
        &dir,
        "panel.grl",
        r#"rule First { when request.body.attempt == 1 then Respond(503, { "busy": true }); Complete(); }
rule Later { when request.body.attempt > 1 then Respond(200, { "ok": true }); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        &r#"scenario "Retry" {
    topology { node Device: "client"; mock Panel: "PANEL"; }
    rule Watch { at 0ms then
        expect delivery Device -> Panel: "POST" "/task" as first within 3s;
        expect delivery Device -> Panel: "POST" "/task" where body.attempt == 2 && body.id == first.body.id within 4s
            else fail "the second attempt carries the first id"; }
    rule Check { at 3s then require that first.body.attempt == 1 && first.source == "Device"; }
}"#
        .replace("PANEL", &panel.display().to_string()),
    );
    let env = environment(
        &dir,
        r#"environment "retry" {
    uut Device { protocol: "http"; url: "http://127.0.0.1:1"; start: "node client.mjs"; cwd: "."; env { PANEL_URL: "${Panel.url}"; } }
    mock Panel { protocol: "http"; listen: "127.0.0.1:0"; }
}"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let outcome = run(&plan, &env, millis(3500), &reserved);
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        failures(&outcome)
    );
    let bound = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "NAME_BOUND")
        .count();
    assert_eq!(bound, 1);
}
