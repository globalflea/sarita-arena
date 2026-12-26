// Copyright (c) 2026 the Sarita project authors

//! HTTPS in live runs (feature `http`): reading PEM files, the listeners' server configuration and handshake, the
//! client settings of Arena's requests to a real node, and the causes of a failed handshake in plain words. One TLS
//! stack: rustls with ring, as reqwest's and tonic's.

mod cause;
mod files;
mod server;

pub(crate) use cause::{REPORT_LIMIT, Reported, cause_in_text, cause_of};
pub(crate) use files::{certificates, check_certificates, check_key, key};
pub(crate) use server::{TlsServer, seen};

use crate::env::ClientTls;

/// `builder` with `tls`: its authority trusted besides the public roots, and its identity presented when a server
/// asks for a client certificate.
pub(crate) fn configure(
    mut builder: reqwest::ClientBuilder,
    tls: &ClientTls,
) -> Result<reqwest::ClientBuilder, String> {
    if let Some(ca) = &tls.ca {
        for certificate in certificates(ca)? {
            let certificate = reqwest::Certificate::from_der(certificate.as_ref())
                .map_err(|e| format!("tls ca {}: {e}", ca.display()))?;
            builder = builder.add_root_certificate(certificate);
        }
    }
    if let (Some(cert), Some(key)) = (&tls.cert, &tls.key) {
        let mut pem =
            std::fs::read(cert).map_err(|e| format!("tls cert {}: {e}", cert.display()))?;
        pem.push(b'\n');
        pem.extend(std::fs::read(key).map_err(|e| format!("tls key {}: {e}", key.display()))?);
        let identity = reqwest::Identity::from_pem(&pem).map_err(|_| {
            format!(
                "tls cert {} and key {} cannot be used together",
                cert.display(),
                key.display()
            )
        })?;
        builder = builder.identity(identity);
    }
    Ok(builder)
}
