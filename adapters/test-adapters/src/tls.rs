// Copyright (c) 2026 the Sarita project authors

//! Test certificates, made when the adapter starts: a certificate authority and, signed by it, the adapter's
//! certificate for `127.0.0.1`, `::1` and `localhost`. Test-only: the keys live as long as the process.

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};

/// PEM texts.
#[derive(Debug, Clone)]
pub struct Certificates {
    /// The certificate authority's certificate (what Arena is told to trust with `ca:`).
    pub ca_pem: String,
    /// The adapter's certificate.
    pub cert_pem: String,
    /// The adapter's private key.
    pub key_pem: String,
}

/// A fresh authority and server certificate.
pub fn make() -> Result<Certificates, rcgen::Error> {
    let mut ca_params = CertificateParams::new(Vec::<String>::new())?;
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "Arena test adapter CA");
    let ca_key = KeyPair::generate()?;
    let ca_cert = ca_params.self_signed(&ca_key)?;
    let issuer = Issuer::new(ca_params, ca_key);
    let names = vec![
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
        "localhost".to_owned(),
    ];
    let mut params = CertificateParams::new(names)?;
    params
        .distinguished_name
        .push(DnType::CommonName, "Arena test adapter");
    let key = KeyPair::generate()?;
    let cert = params.signed_by(&key, &issuer)?;
    Ok(Certificates {
        ca_pem: ca_cert.pem(),
        cert_pem: cert.pem(),
        key_pem: key.serialize_pem(),
    })
}
