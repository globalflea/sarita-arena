// Copyright (c) 2026 the Sarita project authors

//! A suite's `http` hooks to a `uut` reached over HTTPS: the hook's
//! request trusts the uut's `tls { ca }` (without it, the same hook fails on the unknown authority). The server is a
//! second live run's TLS mock; the certificates are made at test time.

#![cfg(feature = "http")]

#[path = "common/certs.rs"]
mod certs;
mod common;

use std::path::Path;
use std::thread;
use std::time::Duration;

use certs::Authority;
use common::{environment, millis, plan, port, run, temp_dir, write};
use sarita_arena_live::suite::{SuiteFile, SuiteOptions, SuiteResult, run_suite};
use sarita_arena_live::{LiveRuntime, ReservedPorts};

fn suite(dir: &Path, server: u16, tls: &str) -> SuiteResult {
    write(
        dir,
        "env.arena",
        &format!(
            r#"environment "e" {{ uut Service {{ protocol: "http"; url: "https://127.0.0.1:{server}"; {tls} }} }}"#
        ),
    );
    write(
        dir,
        "s.arena",
        r#"scenario "S" { topology { node Service: "uut"; } rule Go { at 10ms then expect that 1 == 1; } }"#,
    );
    write(
        dir,
        "suite.arena",
        r#"suite "Hooks" { environment: "env.arena"; scenarios: ["s.arena"]; timeout: 300ms;
    beforeEach { http Service: GET "/hook/before" expect 200; } afterAll { http Service: POST "/hook/after" payload { "n": 1 }; } }"#,
    );
    let file = SuiteFile::load(&dir.join("suite.arena")).unwrap();
    let options = SuiteOptions {
        project_root: dir.to_path_buf(),
        ..SuiteOptions::default()
    };
    let runtime = LiveRuntime::new().unwrap();
    run_suite(&file, &options, &runtime, &mut |l| eprintln!("{l}")).unwrap()
}

#[test]
fn http_hooks_reach_an_https_uut_through_its_tls_authority() {
    let dir = temp_dir("tls-hooks");
    let ca = Authority::new("Test authority");
    let server_dir = dir.join("server");
    std::fs::create_dir_all(&server_dir).unwrap();
    ca.leaf(&["127.0.0.1"], false).write(&server_dir, "good");
    let rules = write(
        &server_dir,
        "echo.grl",
        r#"rule Any { when request.path != nil then Respond(200, { "path": request.path }); Complete(); }"#,
    );
    let plan = plan(
        &server_dir,
        &format!(
            r#"scenario "Server" {{ topology {{ node Peer: "uut"; mock Open: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        &server_dir,
        r#"environment "server" { uut Peer { protocol: "http"; url: "http://127.0.0.1:1"; }
    mock Open { protocol: "http"; listen: "127.0.0.1:0"; tls { cert: "good.pem"; key: "good.key"; } } }"#,
    );
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let open = port(&reserved, "mock Open");
    let server = thread::spawn(move || run(&plan, &env, millis(6000), &reserved));
    thread::sleep(Duration::from_millis(300));

    let trusted = dir.join("trusted");
    std::fs::create_dir_all(&trusted).unwrap();
    ca.write(&trusted, "ca.pem");
    let result = suite(&trusted, open, r#"tls { ca: "ca.pem"; }"#);
    assert_eq!(
        result.exit_code(),
        0,
        "{:?} {:?}",
        result.setup_failures,
        result.entries.first().map(|e| &e.report.failure_reason)
    );

    let untrusted = dir.join("untrusted");
    std::fs::create_dir_all(&untrusted).unwrap();
    let result = suite(&untrusted, open, "");
    let reason = result
        .entries
        .first()
        .and_then(|e| e.report.failure_reason.clone())
        .unwrap_or_default();
    assert!(
        reason.contains("beforeEach hook failed") && reason.contains("unknown authority"),
        "{reason}"
    );

    let outcome = server.join().unwrap();
    let paths: Vec<&str> = outcome
        .frames
        .iter()
        .filter(|f| f.event_type == "DELIVERED" && f.source_node == "Open")
        .map(|f| f.payload.as_str())
        .collect();
    assert_eq!(
        paths
            .iter()
            .filter(|p| p.contains(r#""path":"/hook/before""#))
            .count(),
        1,
        "{paths:?}"
    );
    assert!(
        paths
            .iter()
            .any(|p| p.contains(r#""path":"/hook/after""#) && p.contains(r#""n":1"#)),
        "{paths:?}"
    );
}
