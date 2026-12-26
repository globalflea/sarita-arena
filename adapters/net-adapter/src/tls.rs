// Copyright (c) 2026 the Sarita project authors

//! A node's TLS settings from its `config { }` keys, as a built-in `tls { }` block (guide 18B): `tlsCert`, `tlsKey`,
//! `tlsClientCa`, `tlsClientCertificate` on an HTTP mock (its listener); `tlsCa`, `tlsCert`, `tlsKey` on a real node
//! (the adapter's requests to it). Paths are on the adapter's machine, as the adapter's process sees them (relative to
//! its working folder): a remote adapter cannot read the coordinator's files. The files are read when the
//! listeners start and when the first request goes out.

use std::path::PathBuf;

use sarita_arena_live::net::{ClientTls, ListenerTls};

/// The listener TLS of a mock from its keys (`text` reads a key), if it has any.
pub(crate) fn listener(
    text: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<ListenerTls>, String> {
    let (cert, key) = (text("tlsCert"), text("tlsKey"));
    let client_ca = text("tlsClientCa").map(PathBuf::from);
    let required = match text("tlsClientCertificate").as_deref() {
        None | Some("optional") => false,
        Some("required") => true,
        Some(other) => {
            return Err(format!(
                "tlsClientCertificate must be required or optional, not '{other}'"
            ));
        }
    };
    match (cert, key) {
        (None, None) if client_ca.is_none() && !required => Ok(None),
        (Some(cert), Some(key)) => {
            if required && client_ca.is_none() {
                return Err("tlsClientCertificate: required needs tlsClientCa".into());
            }
            Ok(Some(ListenerTls {
                cert: PathBuf::from(cert),
                key: PathBuf::from(key),
                client_ca,
                client_required: required,
                upstream_ca: None,
            }))
        }
        _ => Err("TLS on a listener needs both tlsCert and tlsKey".into()),
    }
}

/// The client TLS of a real node from its keys, if it has any.
pub(crate) fn client(text: &dyn Fn(&str) -> Option<String>) -> Result<Option<ClientTls>, String> {
    let (ca, cert, key) = (text("tlsCa"), text("tlsCert"), text("tlsKey"));
    if cert.is_some() != key.is_some() {
        return Err("tlsCert and tlsKey go together".into());
    }
    if ca.is_none() && cert.is_none() {
        return Ok(None);
    }
    Ok(Some(ClientTls {
        ca: ca.map(PathBuf::from),
        cert: cert.map(PathBuf::from),
        key: key.map(PathBuf::from),
    }))
}
