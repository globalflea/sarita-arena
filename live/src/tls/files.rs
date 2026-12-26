// Copyright (c) 2026 the Sarita project authors

//! PEM files: certificate chains and private keys without a passphrase (PKCS#8, PKCS#1 or SEC1). Messages name the
//! file and the problem, never its contents.

use std::path::Path;

use rustls_pki_types::pem::{self, PemObject};
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use sarita_arena::lang::SourceLocation;

use crate::LiveError;

/// The certificates in the PEM file at `path`, in order (at least one).
pub(crate) fn certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let certificates = CertificateDer::pem_slice_iter(&bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            format!(
                "{} is not a readable PEM file ({})",
                path.display(),
                plain(&e)
            )
        })?;
    if certificates.is_empty() {
        return Err(format!(
            "{} holds no PEM certificate (-----BEGIN CERTIFICATE-----)",
            path.display()
        ));
    }
    Ok(certificates)
}

/// The private key in the PEM file at `path`. An encrypted key is refused, saying so.
pub(crate) fn key(path: &Path) -> Result<PrivateKeyDer<'static>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if is_encrypted(&bytes) {
        return Err(format!(
            "{} is an encrypted key (it has a passphrase); Arena reads only keys without one: write a copy without \
             it (`openssl pkey -in KEY -out PLAIN`) and keep that copy private",
            path.display()
        ));
    }
    PrivateKeyDer::from_pem_slice(&bytes).map_err(|e| match e {
        pem::Error::NoItemsFound => format!(
            "{} holds no PEM private key (PKCS#8, PKCS#1 or SEC1)",
            path.display()
        ),
        other => format!(
            "{} is not a readable PEM file ({})",
            path.display(),
            plain(&other)
        ),
    })
}

/// [`certificates`] as a located load error for member `what`.
pub(crate) fn check_certificates(
    path: &Path,
    what: &str,
    at: &SourceLocation,
) -> Result<(), LiveError> {
    certificates(path)
        .map(drop)
        .map_err(|e| LiveError::Tls(format!("tls {what}: {e}"), at.clone()))
}

/// [`key`] as a located load error.
pub(crate) fn check_key(path: &Path, at: &SourceLocation) -> Result<(), LiveError> {
    key(path)
        .map(drop)
        .map_err(|e| LiveError::Tls(format!("tls key: {e}"), at.clone()))
}

/// An encrypted PKCS#8 key (`ENCRYPTED PRIVATE KEY`) or a legacy encrypted PEM key (`Proc-Type: 4,ENCRYPTED`).
fn is_encrypted(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----")
        || text.contains("Proc-Type: 4,ENCRYPTED")
}

/// A PEM error without any bytes of the file.
fn plain(error: &pem::Error) -> &'static str {
    match error {
        pem::Error::MissingSectionEnd { .. } => "a section has no END line",
        pem::Error::IllegalSectionStart { .. } => "a BEGIN line is malformed",
        pem::Error::Base64Decode(_) => "a section is not valid base64",
        pem::Error::NoItemsFound => "nothing of the expected kind",
        _ => "malformed",
    }
}
