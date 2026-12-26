// Copyright (c) 2026 the Sarita project authors

//! `serve [--listen 127.0.0.1:7600] [--root DIR] [--token-env NAME | --no-token]`: serve mode, the runner as a local
//! read-only HTTP server (`sarita-arena-serve`). Prints one line with the
//! URL, runs until SIGINT or SIGTERM, then exit code 0; exit code 2 for bad usage, a refusal at start (a
//! non-loopback address without a token or `--no-token`) or an address that cannot be bound. `--no-token` on a
//! non-loopback address (a container's published port) prints one warning line. A build without the Cargo feature
//! `serve` answers
//! that it is not in this build, with exit code 2.

use crate::EXIT_ERROR;
use crate::args::{Spec, UsageError, parse};
use crate::out::err;

/// The options of `serve`.
pub const SPEC: Spec = Spec {
    command: "serve",
    values: &["--listen", "--root", "--token-env"],
    flags: &["--no-token"],
};

/// A build without serve mode: exit code 2 (after the usual checks of the arguments).
#[cfg(not(feature = "serve"))]
pub fn run(args: &[String]) -> Result<u8, UsageError> {
    parse(&SPEC, args)?;
    err(
        "❌ serve needs serve mode, which is not in this build of sarita-arena-runner (built without the Cargo feature `serve`)",
    );
    Ok(EXIT_ERROR)
}

/// Serves until interrupted.
#[cfg(feature = "serve")]
pub fn run(args: &[String]) -> Result<u8, UsageError> {
    use sarita_arena_serve::{DEFAULT_LISTEN, ServeConfig, serve_until_signal};

    use crate::EXIT_PASSED;
    use crate::out::out;

    let parsed = parse(&SPEC, args)?;
    if let Some(extra) = parsed.positional.first() {
        return Err(UsageError::Arguments(format!(
            "unexpected argument for 'serve': {extra}"
        )));
    }
    let listen_text = parsed.value("--listen").unwrap_or(DEFAULT_LISTEN);
    let listen = listen_text.parse().map_err(|_| UsageError::InvalidValue {
        option: "--listen",
        value: listen_text.to_owned(),
        expected: "an IP address and port such as 127.0.0.1:7600".into(),
    })?;
    let no_token = parsed.flag("--no-token");
    if no_token && parsed.value("--token-env").is_some() {
        return Err(UsageError::Arguments(
            "'serve': --no-token and --token-env exclude each other".into(),
        ));
    }
    let token = match parsed.value("--token-env") {
        None => None,
        Some(name) => match std::env::var(name) {
            Ok(token) if !token.is_empty() => Some(token),
            _ => {
                err(&format!(
                    "❌ serve: --token-env {name}: the environment variable {name} is not set or is empty"
                ));
                return Ok(EXIT_ERROR);
            }
        },
    };
    let config = ServeConfig {
        listen,
        root: parsed.value("--root").unwrap_or(".").into(),
        token,
        no_token,
        name: "sarita-arena-runner".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        features: features(),
    };
    let warn = no_token && !listen.ip().is_loopback();
    let served = serve_until_signal(config, |server| {
        if warn {
            err(&format!(
                "⚠️ Warning: serving {} without a token: anyone who can reach this port can use the interface; in a container, publish it on the host's loopback only (-p 127.0.0.1:{port}:{port})",
                server.address(),
                port = server.address().port()
            ));
        }
        out(&format!(
            "Serving {} at {} (read-only; Ctrl-C to stop)",
            server.root().display(),
            server.url()
        ));
    });
    match served {
        Ok(()) => Ok(EXIT_PASSED),
        Err(error) => {
            err(&format!("❌ serve: {error}"));
            Ok(EXIT_ERROR)
        }
    }
}

/// The Cargo features built into this program.
#[cfg(feature = "serve")]
fn features() -> Vec<String> {
    [
        ("live", cfg!(feature = "live")),
        ("http", cfg!(feature = "http")),
        ("mqtt", cfg!(feature = "mqtt")),
        ("adapter", cfg!(feature = "adapter")),
        ("serve", true),
    ]
    .into_iter()
    .filter(|(_, on)| *on)
    .map(|(name, _)| name.to_owned())
    .collect()
}
