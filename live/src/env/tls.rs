// Copyright (c) 2026 the Sarita project authors

//! `tls { }` blocks (guide 18): HTTPS on a mock's or proxy's listener, and for Arena's requests to a `uut`. Read
//! here, with `${…}` replaced in every value and paths taken relative to the environment file; the files are read
//! and checked when the build has HTTP (`crate::tls`), so a block that cannot work is refused before anything starts,
//! at the member that is wrong. File contents are never quoted in a message.

use std::path::PathBuf;

use sarita_arena::lang::SourceLocation;
use sarita_arena::lang::ast::{Component, ComponentKind, TlsBlock};

use super::values::{Urls, interpolate};
use super::{EnvironmentFile, display};
use crate::LiveError;

/// HTTPS on a listener: its certificate chain and key, and, with `client_ca`, the authority client certificates
/// are checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenerTls {
    /// The certificate chain (PEM), leaf first.
    pub cert: PathBuf,
    /// Its private key (PEM, PKCS#8, PKCS#1 or SEC1, without a passphrase).
    pub key: PathBuf,
    /// The authority (PEM) that client certificates must chain to; the listener then asks for one.
    pub client_ca: Option<PathBuf>,
    /// `clientCertificate: required;`: a client without a valid certificate is refused in the handshake.
    pub client_required: bool,
    /// A proxy's `ca`: the authority of its upstream, when the proxied node is not a `uut` (a `uut`'s own `tls`
    /// serves otherwise).
    pub upstream_ca: Option<PathBuf>,
}

/// HTTPS for Arena's requests to a real node: an authority added to the public ones, and a client identity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientTls {
    /// An authority (PEM) trusted besides the public roots.
    pub ca: Option<PathBuf>,
    /// The client certificate chain (PEM).
    pub cert: Option<PathBuf>,
    /// Its private key (PEM).
    pub key: Option<PathBuf>,
}

const LISTENER_KEYS: &str = "cert, key, clientCa, clientCertificate";
const PROXY_KEYS: &str = "cert, key, clientCa, clientCertificate, ca";
const UUT_KEYS: &str = "ca, cert, key";

/// The members of `block`, interpolated, by name; a member not in `known` is refused.
struct Members<'a> {
    block: &'a TlsBlock,
    file: &'a EnvironmentFile,
    urls: &'a Urls,
    env: &'a std::collections::BTreeMap<String, String>,
    subject: String,
}

impl Members<'_> {
    fn check_names(&self, known: &str) -> Result<(), LiveError> {
        for (name, _, at) in &self.block.members {
            if !known.split(", ").any(|k| k == name) {
                let text = format!(
                    "unknown tls property '{name}' on {} (known: {known})",
                    self.subject
                );
                return Err(LiveError::Tls(text, at.clone()));
            }
        }
        Ok(())
    }

    fn text(&self, name: &str) -> Result<Option<(String, SourceLocation)>, LiveError> {
        let Some((value, at)) = self.block.get(name) else {
            return Ok(None);
        };
        let value = interpolate(value, self.urls, self.env, at)?;
        Ok(Some((value, at.clone())))
    }

    fn path(&self, name: &str) -> Result<Option<(PathBuf, SourceLocation)>, LiveError> {
        Ok(self
            .text(name)?
            .map(|(value, at)| (self.file.relative(&value), at)))
    }

    fn missing(&self, name: &str) -> LiveError {
        let text = format!("tls on {} needs '{name}'", self.subject);
        LiveError::Tls(text, self.block.location.clone())
    }
}

/// The listener TLS of a mock or proxy `component`, if it has a block.
pub(crate) fn listener_tls(
    component: &Component,
    file: &EnvironmentFile,
    urls: &Urls,
    env: &std::collections::BTreeMap<String, String>,
) -> Result<Option<ListenerTls>, LiveError> {
    let Some(block) = &component.tls else {
        return Ok(None);
    };
    let members = Members {
        block,
        file,
        urls,
        env,
        subject: format!("{} {}", component.kind, display(&component.name)),
    };
    let proxy = component.kind == ComponentKind::Proxy;
    members.check_names(if proxy { PROXY_KEYS } else { LISTENER_KEYS })?;
    let (cert, cert_at) = members
        .path("cert")?
        .ok_or_else(|| members.missing("cert"))?;
    let (key, key_at) = members.path("key")?.ok_or_else(|| members.missing("key"))?;
    let client_ca = members.path("clientCa")?;
    let client_required = match members.text("clientCertificate")? {
        None => false,
        Some((value, _)) if value == "optional" => false,
        Some((value, at)) if value == "required" => {
            if client_ca.is_none() {
                let text = format!(
                    "clientCertificate: required on {} needs 'clientCa' (the authority client certificates are \
                     checked against)",
                    members.subject
                );
                return Err(LiveError::Tls(text, at));
            }
            true
        }
        Some((value, at)) => {
            let text = format!("clientCertificate must be required or optional, not '{value}'");
            return Err(LiveError::Tls(text, at));
        }
    };
    let upstream_ca = members.path("ca")?;
    #[cfg(feature = "http")]
    {
        crate::tls::check_certificates(&cert, "cert", &cert_at)?;
        crate::tls::check_key(&key, &key_at)?;
        if let Some((ca, at)) = &client_ca {
            crate::tls::check_certificates(ca, "clientCa", at)?;
        }
        if let Some((ca, at)) = &upstream_ca {
            crate::tls::check_certificates(ca, "ca", at)?;
        }
    }
    #[cfg(not(feature = "http"))]
    let _ = (&cert_at, &key_at);
    Ok(Some(ListenerTls {
        cert,
        key,
        client_ca: client_ca.map(|(p, _)| p),
        client_required,
        upstream_ca: upstream_ca.map(|(p, _)| p),
    }))
}

/// The client TLS of a `uut` at `url`, if it has a block.
pub(crate) fn client_tls(
    component: &Component,
    url: &str,
    file: &EnvironmentFile,
    urls: &Urls,
    env: &std::collections::BTreeMap<String, String>,
) -> Result<Option<ClientTls>, LiveError> {
    let Some(block) = &component.tls else {
        return Ok(None);
    };
    let members = Members {
        block,
        file,
        urls,
        env,
        subject: format!("uut {}", display(&component.name)),
    };
    members.check_names(UUT_KEYS)?;
    if !url.starts_with("https://") {
        let text = format!(
            "tls on {} needs an https:// url (its url is '{url}')",
            members.subject
        );
        return Err(LiveError::Tls(text, block.location.clone()));
    }
    let ca = members.path("ca")?;
    let cert = members.path("cert")?;
    let key = members.path("key")?;
    match (&cert, &key) {
        (Some((_, at)), None) => {
            let text = format!("tls on {} has 'cert' without 'key'", members.subject);
            return Err(LiveError::Tls(text, at.clone()));
        }
        (None, Some((_, at))) => {
            let text = format!("tls on {} has 'key' without 'cert'", members.subject);
            return Err(LiveError::Tls(text, at.clone()));
        }
        _ => {}
    }
    #[cfg(feature = "http")]
    {
        if let Some((ca, at)) = &ca {
            crate::tls::check_certificates(ca, "ca", at)?;
        }
        if let (Some((cert, cert_at)), Some((key, key_at))) = (&cert, &key) {
            crate::tls::check_certificates(cert, "cert", cert_at)?;
            crate::tls::check_key(key, key_at)?;
        }
    }
    Ok(Some(ClientTls {
        ca: ca.map(|(p, _)| p),
        cert: cert.map(|(p, _)| p),
        key: key.map(|(p, _)| p),
    }))
}

/// A `tls` block where none can be: on an adapter, a `real`, a broker, an MQTT mock or a node
/// `behind` an adapter.
pub(crate) fn misplaced(component: &Component, behind: bool) -> Option<LiveError> {
    let block = component.tls.as_ref()?;
    let why = match component.kind {
        ComponentKind::Mock | ComponentKind::Uut if behind => {
            " (a node behind an adapter: give the adapter its TLS settings in `config { }`)"
        }
        ComponentKind::Mock if super::protocol::is_mqtt(component) => {
            " (MQTT mocks have no TLS in this version)"
        }
        ComponentKind::Mock | ComponentKind::Proxy | ComponentKind::Uut => return None,
        ComponentKind::Real | ComponentKind::Broker | ComponentKind::Adapter => "",
    };
    let text = format!(
        "a tls block is not allowed on {} {}{why}",
        component.kind,
        display(&component.name)
    );
    Some(LiveError::Tls(text, block.location.clone()))
}
