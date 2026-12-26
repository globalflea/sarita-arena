// Copyright (c) 2026 the Sarita project authors

//! Why a TLS handshake failed, in plain words, and which failures were already reported: each distinct cause is
//! reported once per peer and listener or node, and at most [`REPORT_LIMIT`] of them in a run (a client that retries
//! must not flood the trace).

use std::collections::BTreeSet;
use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};

use rustls::{AlertDescription, CertificateError};

/// The most distinct handshake failures reported in a run; one more line says that later ones are not.
pub(crate) const REPORT_LIMIT: usize = 32;

/// The TLS cause in `error` or its sources, in plain words; `None` when the error has nothing to do with TLS.
pub(crate) fn cause_of(error: &(dyn Error + 'static)) -> Option<String> {
    let mut next = Some(error);
    while let Some(current) = next {
        if let Some(tls) = current.downcast_ref::<rustls::Error>() {
            return Some(plain(tls));
        }
        // An I/O error's `source` skips the error it wraps: look inside.
        if let Some(io) = current.downcast_ref::<std::io::Error>()
            && let Some(inner) = io.get_ref()
            && let Some(tls) = inner.downcast_ref::<rustls::Error>()
        {
            return Some(plain(tls));
        }
        next = current.source();
    }
    None
}

/// The TLS cause in an error's text, for errors that carry rustls's message but not the error itself (a connection
/// error of the HTTP client wraps it as text): rustls's own wording, as it writes it.
pub(crate) fn cause_in_text(text: &str) -> Option<String> {
    let rest = text
        .split_once("invalid peer certificate: ")
        .map(|(_, r)| r)
        .or_else(|| text.split_once("received fatal alert: ").map(|(_, r)| r))?;
    let has = |words: &[&str]| words.iter().any(|w| rest.starts_with(w));
    let cause = if has(&["UnknownIssuer", "unknown issuer"]) {
        "unknown authority (the certificate is not signed by an authority this side trusts)"
    } else if has(&["certificate expired", "Expired"]) {
        "expired certificate"
    } else if has(&["certificate not valid yet", "NotValidYet"]) {
        "certificate not valid yet"
    } else if has(&["certificate not valid for name", "NotValidForName"]) {
        "name mismatch (the certificate is not for the name or address that was asked for)"
    } else if has(&["UnknownCA"]) {
        "unknown authority (the peer does not trust this side's certificate)"
    } else if has(&["CertificateRequired"]) {
        "no client certificate (the peer requires one)"
    } else if has(&["CertificateExpired"]) {
        "expired certificate (the peer says this side's certificate expired)"
    } else if has(&["BadCertificate", "CertificateUnknown"]) {
        "the peer refused this side's certificate"
    } else {
        return Some(format!(
            "invalid certificate or handshake ({})",
            rest.trim()
        ));
    };
    Some(cause.to_owned())
}

/// A rustls error as a cause: unknown authority, expired, name mismatch, no client certificate, protocol error.
pub(crate) fn plain(error: &rustls::Error) -> String {
    use rustls::Error as E;
    match error {
        E::InvalidCertificate(certificate) => match certificate {
            CertificateError::UnknownIssuer => {
                "unknown authority (the certificate is not signed by an authority this side trusts)"
                    .into()
            }
            CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
                "expired certificate".into()
            }
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
                "certificate not valid yet".into()
            }
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                "name mismatch (the certificate is not for the name or address that was asked for)"
                    .into()
            }
            other => format!("invalid certificate ({other:?})"),
        },
        E::NoCertificatesPresented => "no client certificate (this side requires one)".into(),
        E::AlertReceived(alert) => match alert {
            AlertDescription::UnknownCA => {
                "unknown authority (the peer does not trust this side's certificate)".into()
            }
            AlertDescription::CertificateExpired => {
                "expired certificate (the peer says this side's certificate expired)".into()
            }
            AlertDescription::CertificateRequired => {
                "no client certificate (the peer requires one)".into()
            }
            AlertDescription::BadCertificate | AlertDescription::CertificateUnknown => {
                "the peer refused this side's certificate".into()
            }
            other => format!("the peer ended the handshake ({other:?})"),
        },
        E::InappropriateMessage { .. }
        | E::InappropriateHandshakeMessage { .. }
        | E::InvalidMessage(_)
        | E::PeerIncompatible(_)
        | E::PeerMisbehaved(_) => format!("protocol error ({error})"),
        other => other.to_string(),
    }
}

/// The handshake failures already reported in a run, shared by its listeners and clients.
#[derive(Debug, Clone, Default)]
pub(crate) struct Reported(Arc<Mutex<BTreeSet<String>>>);

impl Reported {
    /// Whether `key` (subject, peer and cause) is new and may be reported; `Some(false)` once, when the limit is
    /// reached (say so), `None` for every later or repeated one.
    pub(crate) fn first(&self, key: String) -> Option<bool> {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.contains(&key) {
            return None;
        }
        match seen.len() {
            n if n < REPORT_LIMIT => {
                seen.insert(key);
                Some(true)
            }
            n if n == REPORT_LIMIT => {
                seen.insert(String::new());
                Some(false)
            }
            _ => None,
        }
    }
}
