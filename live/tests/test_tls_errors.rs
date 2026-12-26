// Copyright (c) 2026 the Sarita project authors

//! `tls { }` blocks that cannot work are refused when the environment is read, at the member (or block) that is
//! wrong, with the reason. File contents are never quoted.

#![cfg(feature = "http")]
// The cases are written alike with `format!`, also those that interpolate nothing.
#![allow(clippy::useless_format)]

#[path = "common/certs.rs"]
mod certs;
mod common;

use std::collections::BTreeMap;

use certs::Authority;
use common::{environment, plan, temp_dir, write};
use sarita_arena_live::env::{BoundPorts, resolve};

#[test]
fn every_tls_load_error_names_its_place_and_cause() {
    let dir = temp_dir("tls-errors");
    let ca = Authority::new("Test authority");
    ca.write(&dir, "ca.pem");
    ca.leaf(&["127.0.0.1"], false).write(&dir, "server");
    write(&dir, "notes.txt", "not a certificate\n");
    write(
        &dir,
        "locked.key",
        "-----BEGIN ENCRYPTED PRIVATE KEY-----\nMIIB\n-----END ENCRYPTED PRIVATE KEY-----\n",
    );
    write(
        &dir,
        "d.grl",
        r#"rule R { when start == true then Complete(); }"#,
    );
    let plan = plan(
        &dir,
        r#"scenario "S" { topology { node Service: "uut"; node Gate: "gateway"; mock Device: "d.grl"; } }"#,
    );
    let good = r#"cert: "server.pem"; key: "server.key";"#;
    let cases: Vec<(String, &str)> = vec![
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ key: "server.key"; }} }}"#
            ),
            "tls on mock Device needs 'cert'",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ cert: "server.pem"; }} }}"#
            ),
            "tls on mock Device needs 'key'",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ {good} colour: "blue"; }} }}"#
            ),
            "unknown tls property 'colour' on mock Device (known: cert, key, clientCa, clientCertificate)",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ {good} clientCertificate: required; }} }}"#
            ),
            "clientCertificate: required on mock Device needs 'clientCa'",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ {good} clientCertificate: sometimes; }} }}"#
            ),
            "clientCertificate must be required or optional, not 'sometimes'",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ cert: "missing.pem"; key: "server.key"; }} }}"#
            ),
            "tls cert: cannot read",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ cert: "notes.txt"; key: "server.key"; }} }}"#
            ),
            "notes.txt holds no PEM certificate",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ cert: "server.pem"; key: "locked.key"; }} }}"#
            ),
            "locked.key is an encrypted key",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ cert: "server.pem"; key: "ca.pem"; }} }}"#
            ),
            "ca.pem holds no PEM private key",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "http"; listen: "127.0.0.1:0"; tls {{ cert: "${{NO_SUCH_VARIABLE}}"; key: "server.key"; }} }}"#
            ),
            "cannot resolve ${NO_SUCH_VARIABLE}",
        ),
        (
            format!(
                r#"uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; tls {{ ca: "ca.pem"; }} }}"#
            ),
            "tls on uut Service needs an https:// url (its url is 'http://127.0.0.1:1')",
        ),
        (
            format!(
                r#"uut Service {{ protocol: "http"; url: "https://127.0.0.1:1"; tls {{ cert: "server.pem"; }} }}"#
            ),
            "tls on uut Service has 'cert' without 'key'",
        ),
        (
            format!(
                r#"uut Service {{ protocol: "http"; url: "https://127.0.0.1:1"; tls {{ key: "server.key"; }} }}"#
            ),
            "tls on uut Service has 'key' without 'cert'",
        ),
        (
            format!(
                r#"uut Service {{ protocol: "http"; url: "https://127.0.0.1:1"; tls {{ clientCa: "ca.pem"; }} }}"#
            ),
            "unknown tls property 'clientCa' on uut Service (known: ca, cert, key)",
        ),
        (
            format!(
                r#"mock Device {{ protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; tls {{ {good} }} }}"#
            ),
            "a tls block is not allowed on mock Device (MQTT mocks have no TLS in this version)",
        ),
        (
            format!(r#"adapter Plc {{ start: "x"; tls {{ {good} }} }}"#),
            "a tls block is not allowed on adapter Plc",
        ),
        (
            format!(
                r#"proxy Gate {{ protocol: "http"; listen: "127.0.0.1:0"; upstream: "https://127.0.0.1:1"; tls {{ {good} clientCa: "ca.pem"; ca: "notes.txt"; }} }}"#
            ),
            "tls ca: ",
        ),
    ];
    for (component, wanted) in cases {
        let needs_service = !component.starts_with("uut Service");
        let needs_device = !component.starts_with("mock Device");
        let text = format!(
            "environment \"t\" {{\n    {}\n    {}\n    {component}\n}}",
            if needs_service {
                r#"uut Service { protocol: "http"; url: "http://127.0.0.1:1"; }"#
            } else {
                ""
            },
            if needs_device {
                r#"mock Device { protocol: "http"; listen: "127.0.0.1:0"; }"#
            } else {
                ""
            },
        );
        let env = environment(&dir, &text);
        let error = resolve(&env, &plan, &BTreeMap::new(), &BoundPorts::default())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        eprintln!("MESSAGE {error}");
        assert!(error.starts_with("env.arena:4:"), "{component}: {error}");
        assert!(error.contains(wanted), "{component}: {error}");
        // Never a byte of a key or certificate.
        assert!(!error.contains("MII"), "{error}");
    }
}
