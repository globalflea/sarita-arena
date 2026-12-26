// Copyright (c) 2026 the Sarita project authors

//! What every request passes before a handler: the Host header (closes DNS rebinding), the bearer token when the
//! server has one (compared in constant time), and the size of a declared body.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::error::{ApiError, ErrorKind};

/// The largest request body accepted (by its `Content-Length`; no endpoint of this piece reads a body).
pub(crate) const MAX_BODY: u64 = 1024 * 1024;

/// The checks of one server.
#[derive(Debug, Clone)]
pub(crate) struct Guard {
    /// The bound address (the port actually chosen, when port 0 was asked for).
    pub(crate) listen: SocketAddr,
    /// The token every request must carry, if any.
    pub(crate) token: Option<String>,
    /// A non-loopback address served without a token (`--no-token`): the Host check is narrowed.
    pub(crate) open: bool,
}

impl Guard {
    /// Whether a request's `Host` header is allowed: `localhost`, `127.0.0.1`, `[::1]` or the listen address, with
    /// the bound port (no port: 80). With an unspecified listen address (`0.0.0.0`, `[::]`) and a token, any host
    /// name with the bound port. Open (`--no-token`): a loopback name with any port (a container's port published on
    /// the host under another number) or a specific listen address with the bound port; never another name, so a
    /// page whose name was rebound to this machine's address is refused. No header: refused.
    pub(crate) fn host_allowed(&self, host: Option<&str>) -> bool {
        let Some((name, port)) = host.and_then(split_host) else {
            return false;
        };
        let name = name.to_ascii_lowercase();
        let ip = self.listen.ip();
        let listen_name = if ip.is_ipv6() {
            format!("[{ip}]")
        } else {
            ip.to_string()
        };
        let loopback_name = ["localhost", "127.0.0.1", "[::1]"].contains(&name.as_str());
        let bound_port = port == self.listen.port();
        if self.open {
            return loopback_name || (bound_port && !ip.is_unspecified() && name == listen_name);
        }
        bound_port && (ip.is_unspecified() || loopback_name || name == listen_name)
    }

    /// Whether an `Authorization` header carries the server's token (always true without one).
    pub(crate) fn token_ok(&self, authorization: Option<&str>) -> bool {
        let Some(token) = &self.token else {
            return true;
        };
        authorization
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|given| constant_time_eq(given.as_bytes(), token.as_bytes()))
    }
}

/// `name` and port of a Host header value (`name`, `name:port`, `[v6]`, `[v6]:port`); `None` when malformed.
fn split_host(host: &str) -> Option<(&str, u16)> {
    let (name, port) = if host.starts_with('[') {
        let end = host.find(']')?;
        let (name, rest) = host.split_at(end.checked_add(1)?);
        match rest {
            "" => (name, None),
            _ => (name, Some(rest.strip_prefix(':')?)),
        }
    } else {
        match host.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host, None),
        }
    };
    let port = match port {
        None => 80,
        Some(port) => port.parse().ok()?,
    };
    (!name.is_empty()).then_some((name, port))
}

/// Byte equality in time that depends only on the lengths.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The middleware: Host (403), then token (401), then a declared body over [`MAX_BODY`] (413).
pub(crate) async fn check(
    State(guard): State<Arc<Guard>>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    if !guard.host_allowed(text(header::HOST)) {
        return ApiError::new(
            ErrorKind::Forbidden,
            "the Host header does not name this server",
        )
        .into_response();
    }
    if !guard.token_ok(text(header::AUTHORIZATION)) {
        return ApiError::new(
            ErrorKind::Unauthorized,
            "a valid 'Authorization: Bearer <token>' header is required",
        )
        .into_response();
    }
    let declared = text(header::CONTENT_LENGTH).and_then(|length| length.parse::<u64>().ok());
    if declared.is_some_and(|length| length > MAX_BODY) {
        return ApiError::new(
            ErrorKind::TooLarge,
            format!("request bodies are limited to {MAX_BODY} bytes"),
        )
        .into_response();
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(listen: &str, token: Option<&str>) -> Guard {
        Guard {
            listen: listen.parse().unwrap(),
            token: token.map(str::to_owned),
            open: false,
        }
    }

    #[test]
    fn loopback_names_with_the_bound_port_are_allowed() {
        let g = guard("127.0.0.1:7600", None);
        for host in [
            "127.0.0.1:7600",
            "localhost:7600",
            "LOCALHOST:7600",
            "[::1]:7600",
        ] {
            assert!(g.host_allowed(Some(host)), "{host}");
        }
        for host in [
            "127.0.0.1:7601",
            "localhost",
            "evil.example:7600",
            "127.0.0.1:",
            "[::1",
            ":7600",
            "a:b:c",
        ] {
            assert!(!g.host_allowed(Some(host)), "{host}");
        }
        assert!(!g.host_allowed(None));
        assert!(guard("127.0.0.1:80", None).host_allowed(Some("localhost")));
        assert!(guard("[::1]:9", None).host_allowed(Some("[::1]:9")));
    }

    #[test]
    fn a_specific_address_is_allowed_by_name_an_unspecified_one_by_port() {
        let g = guard("192.168.1.20:7600", Some("t"));
        assert!(g.host_allowed(Some("192.168.1.20:7600")));
        assert!(!g.host_allowed(Some("other.example:7600")));
        let any = guard("0.0.0.0:7600", Some("t"));
        assert!(any.host_allowed(Some("machine.example:7600")));
        assert!(!any.host_allowed(Some("machine.example:7601")));
    }

    #[test]
    fn an_open_server_allows_loopback_names_on_any_port_and_no_other_name() {
        let mut any = guard("0.0.0.0:7600", None);
        any.open = true;
        for host in [
            "localhost:7600",
            "127.0.0.1:54321",
            "[::1]:8080",
            "LOCALHOST",
        ] {
            assert!(any.host_allowed(Some(host)), "{host}");
        }
        for host in [
            "machine.example:7600",
            "0.0.0.0:7600",
            "rebound.example:54321",
        ] {
            assert!(!any.host_allowed(Some(host)), "{host}");
        }
        let mut specific = guard("192.168.1.20:7600", None);
        specific.open = true;
        assert!(specific.host_allowed(Some("192.168.1.20:7600")));
        assert!(!specific.host_allowed(Some("192.168.1.20:7601")));
        assert!(specific.host_allowed(Some("localhost:9000")));
        assert!(!specific.host_allowed(None));
    }

    #[test]
    fn the_token_must_match_exactly() {
        assert!(guard("127.0.0.1:1", None).token_ok(None));
        let g = guard("127.0.0.1:1", Some("s3cret"));
        assert!(g.token_ok(Some("Bearer s3cret")));
        for value in [
            None,
            Some("Bearer s3cre"),
            Some("Bearer s3cret2"),
            Some("bearer s3cret"),
            Some("s3cret"),
            Some("Bearer "),
        ] {
            assert!(!g.token_ok(value), "{value:?}");
        }
        assert!(constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"a", b"b"));
    }
}
