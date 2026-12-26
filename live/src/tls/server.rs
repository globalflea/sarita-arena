// Copyright (c) 2026 the Sarita project authors

//! A listener's TLS: its server configuration (HTTP/1.1 only, announced by ALPN as plain listeners serve it), and
//! what a request's `request.tls` tells a mock about the connection it came on.

use std::sync::Arc;

use rustls::ServerConfig;
use rustls::server::WebPkiClientVerifier;
use sarita_arena::value::{Object, Value};
use tokio_rustls::TlsAcceptor;

use super::{certificates, key};
use crate::env::ListenerTls;

/// A listener's TLS, ready to accept connections.
#[derive(Clone)]
pub(crate) struct TlsServer {
    /// The handshake.
    pub(crate) acceptor: TlsAcceptor,
}

impl TlsServer {
    /// The server for `tls`: its files read again (they were checked when the environment was read).
    pub(crate) fn new(tls: &ListenerTls) -> Result<TlsServer, String> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = ServerConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?;
        let builder = match &tls.client_ca {
            None => builder.with_no_client_auth(),
            Some(ca) => {
                let mut roots = rustls::RootCertStore::empty();
                for certificate in certificates(ca)? {
                    roots
                        .add(certificate)
                        .map_err(|e| format!("tls clientCa {}: {e}", ca.display()))?;
                }
                let verifier =
                    WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider);
                let verifier = if tls.client_required {
                    verifier
                } else {
                    verifier.allow_unauthenticated()
                };
                let verifier = verifier
                    .build()
                    .map_err(|e| format!("tls clientCa {}: {e}", ca.display()))?;
                builder.with_client_cert_verifier(verifier)
            }
        };
        let mut config = builder
            .with_single_cert(certificates(&tls.cert)?, key(&tls.key)?)
            .map_err(|e| {
                format!(
                    "tls cert {} and key {} cannot be used together ({e})",
                    tls.cert.display(),
                    tls.key.display()
                )
            })?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(TlsServer {
            acceptor: TlsAcceptor::from(Arc::new(config)),
        })
    }
}

/// `request.tls` of a request that came on `connection`: `{ "clientCertificate": { "present": bool,
/// "fingerprint": SHA-256 of the leaf certificate's DER in lower-case hex, or null } }`.
pub(crate) fn seen(connection: &rustls::ServerConnection) -> Value {
    let leaf = connection
        .peer_certificates()
        .and_then(|chain| chain.first());
    let fingerprint = leaf.map_or(Value::Null, |der| {
        let digest = ring::digest::digest(&ring::digest::SHA256, der.as_ref());
        let hex: String = digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Value::String(hex)
    });
    let certificate = Object::from([
        ("present".to_owned(), Value::Boolean(leaf.is_some())),
        ("fingerprint".to_owned(), fingerprint),
    ]);
    Value::Object(Object::from([(
        "clientCertificate".to_owned(),
        Value::Object(certificate),
    )]))
}
