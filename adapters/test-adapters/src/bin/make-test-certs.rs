// Copyright (c) 2026 the Sarita project authors

//! Test certificates for the self-tests' HTTPS cases (test-only): `make-test-certs DIR` writes, made fresh each
//! time, a test authority (`ca.pem`), a server certificate for `127.0.0.1` and `localhost` (`server.pem`,
//! `server.key`) and a client certificate (`client.pem`, `client.key`) it signed, and a client certificate signed by
//! another authority (`stranger.pem`, `stranger.key`). The keys are for tests only; DIR is the run's output folder.

#![deny(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};

fn main() -> ExitCode {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: make-test-certs DIR");
        return ExitCode::from(2);
    };
    match make(Path::new(&dir)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("make-test-certs: {error}");
            ExitCode::FAILURE
        }
    }
}

fn authority(name: &str) -> Result<(String, Issuer<'static, KeyPair>), rcgen::Error> {
    let mut params = CertificateParams::new(Vec::<String>::new())?;
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.distinguished_name.push(DnType::CommonName, name);
    let key = KeyPair::generate()?;
    let pem = params.self_signed(&key)?.pem();
    Ok((pem, Issuer::new(params, key)))
}

fn leaf(
    issuer: &Issuer<'static, KeyPair>,
    names: &[&str],
) -> Result<(String, String), rcgen::Error> {
    let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    let mut params = CertificateParams::new(names)?;
    params
        .distinguished_name
        .push(DnType::CommonName, "Arena self-test");
    let key = KeyPair::generate()?;
    let cert = params.signed_by(&key, issuer)?;
    Ok((cert.pem(), key.serialize_pem()))
}

fn make(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (ca, issuer) = authority("Arena self-test authority").map_err(|e| e.to_string())?;
    let (_, other) = authority("Another authority").map_err(|e| e.to_string())?;
    let server = leaf(&issuer, &["127.0.0.1", "localhost"]).map_err(|e| e.to_string())?;
    let client = leaf(&issuer, &["client"]).map_err(|e| e.to_string())?;
    let stranger = leaf(&other, &["client"]).map_err(|e| e.to_string())?;
    let files = [
        ("ca.pem", ca),
        ("server.pem", server.0),
        ("server.key", server.1),
        ("client.pem", client.0),
        ("client.key", client.1),
        ("stranger.pem", stranger.0),
        ("stranger.key", stranger.1),
    ];
    for (name, text) in files {
        std::fs::write(dir.join(name), text).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}
