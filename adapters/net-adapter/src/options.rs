// Copyright (c) 2026 the Sarita project authors

//! The command line: where to serve, the token, the advertised host, and the allowlists that bound what a session
//! may make this program do.

use std::net::SocketAddr;
use std::path::PathBuf;

use sarita_arena_adapter::Listen;

/// The usage text (`--help`).
pub(crate) const USAGE: &str = "\
usage: sarita-arena-net-adapter [options]

Serves HTTP and MQTT nodes of Sarita Arena live runs as a protocol adapter: the built-in live transports' code
in a program of its own, so the protocol end of a run can sit next to the system under test.

Without --listen it serves the Unix domain socket Arena names in ARENA_ADAPTER_SOCKET (a local adapter that Arena
starts: `adapter Net { start: \"sarita-arena-net-adapter\"; }`). With --listen it is a long-lived remote adapter
(`adapter Net { connect: \"tls://host:7400\"; token: \"${TOKEN}\"; ca: \"ca.pem\"; }`) serving one session at a time.

options:
  --listen tls://ADDR:PORT   serve TCP with TLS (needs --cert and --key)
  --listen tcp://ADDR:PORT   serve plain TCP (loopback addresses only)
  --cert FILE --key FILE     the TLS certificate chain and its private key (PEM)
  --token-env NAME           refuse sessions whose token is not the value of environment variable NAME
                             (required with tls://)
  --advertise HOST           the host the mocks' addresses (${Mock.url}) name, instead of their listen host
  --allow-listen PORTS       ports a mock may listen on: 3900-3999,8080 (0 allows a free port); default any
  --allow-connect HOSTS      hosts (or host:port) a real node's url or an MQTT broker may be; default any
  --version                  print the version
  --help                     print this text
";

/// What a session may do, and how mocks are addressed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Settings {
    /// `--advertise`.
    pub(crate) advertise: Option<String>,
    /// `--allow-listen`: inclusive port ranges.
    pub(crate) listen: Option<Vec<(u16, u16)>>,
    /// `--allow-connect`: hosts, or `host:port`.
    pub(crate) connect: Option<Vec<String>>,
}

impl Settings {
    /// Whether a mock may listen on `port`.
    pub(crate) fn listen_allowed(&self, port: u16) -> Result<(), String> {
        match &self.listen {
            Some(ranges) if !ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&port)) => {
                Err(format!("port {port} is not allowed by --allow-listen"))
            }
            _ => Ok(()),
        }
    }

    /// Whether a real node or broker at `host`:`port` may be reached.
    pub(crate) fn connect_allowed(&self, host: &str, port: u16) -> Result<(), String> {
        match &self.connect {
            Some(allowed)
                if !allowed
                    .iter()
                    .any(|a| a == host || *a == format!("{host}:{port}")) =>
            {
                Err(format!("{host}:{port} is not allowed by --allow-connect"))
            }
            _ => Ok(()),
        }
    }
}

/// The parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// Serve.
    Serve {
        /// Where.
        listen: Listen,
        /// The environment variable that holds the token.
        token_env: Option<String>,
        /// What sessions may do.
        settings: Settings,
    },
    /// `--help`.
    Help,
    /// `--version`.
    Version,
}

/// Parses `args` (without the program name).
pub(crate) fn parse(args: &[String]) -> Result<Command, String> {
    let mut listen: Option<String> = None;
    let (mut cert, mut key, mut token_env) = (None, None, None);
    let mut settings = Settings::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--help" | "-h" => return Ok(Command::Help),
            "--version" => return Ok(Command::Version),
            "--listen" => listen = Some(value()?),
            "--cert" => cert = Some(PathBuf::from(value()?)),
            "--key" => key = Some(PathBuf::from(value()?)),
            "--token-env" => token_env = Some(value()?),
            "--advertise" => settings.advertise = Some(value()?),
            "--allow-listen" => settings.listen = Some(ports(&value()?)?),
            "--allow-connect" => {
                let hosts = value()?.split(',').map(|h| h.trim().to_owned()).collect();
                settings.connect = Some(hosts);
            }
            other => return Err(format!("unknown option '{other}' (see --help)")),
        }
    }
    let listen = match listen {
        None => Listen::from_env().map_err(|_| {
            "no ARENA_ADAPTER_SOCKET: Arena starts this program as a local adapter; to run it yourself, give --listen"
                .to_owned()
        })?,
        Some(text) => place(&text, cert, key, token_env.is_some())?,
    };
    Ok(Command::Serve {
        listen,
        token_env,
        settings,
    })
}

fn place(
    text: &str,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
    token: bool,
) -> Result<Listen, String> {
    let address = |rest: &str| -> Result<SocketAddr, String> {
        rest.parse()
            .map_err(|_| format!("invalid --listen address '{rest}' (ADDR:PORT, IPv6 in brackets)"))
    };
    if let Some(rest) = text.strip_prefix("tls://") {
        let (Some(certificate), Some(key)) = (cert, key) else {
            return Err("--listen tls://… needs --cert and --key".into());
        };
        if !token {
            return Err("--listen tls://… needs --token-env (the token sessions must give)".into());
        }
        return Ok(Listen::Tls {
            address: address(rest)?,
            certificate,
            key,
        });
    }
    if let Some(rest) = text.strip_prefix("tcp://") {
        let address = address(rest)?;
        if !address.ip().is_loopback() {
            return Err(format!(
                "--listen tcp://{address}: plain TCP only on a loopback address; use tls://"
            ));
        }
        return Ok(Listen::Tcp(address));
    }
    Err(format!(
        "invalid --listen '{text}' (tls://ADDR:PORT or tcp://127.0.0.1:PORT)"
    ))
}

/// `3900-3999,8080`.
fn ports(text: &str) -> Result<Vec<(u16, u16)>, String> {
    text.split(',')
        .map(|part| {
            let part = part.trim();
            let parse = |p: &str| {
                p.trim()
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --allow-listen '{text}'"))
            };
            match part.split_once('-') {
                Some((lo, hi)) => Ok((parse(lo)?, parse(hi)?)),
                None => parse(part).map(|p| (p, p)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn places_and_allowlists_are_checked() {
        let tls = parse(&args(
            "--listen tls://0.0.0.0:7400 --cert c --key k --token-env T",
        ));
        assert!(matches!(
            tls,
            Ok(Command::Serve {
                listen: Listen::Tls { .. },
                ..
            })
        ));
        assert!(parse(&args("--listen tls://0.0.0.0:7400 --cert c --key k")).is_err());
        assert!(parse(&args("--listen tcp://10.0.0.1:7400")).is_err());
        assert!(parse(&args("--listen tcp://127.0.0.1:7400")).is_ok());
        let settings = Settings {
            listen: Some(ports("3900-3999,0").unwrap()),
            connect: Some(vec!["127.0.0.1".into(), "broker:1883".into()]),
            advertise: None,
        };
        assert!(settings.listen_allowed(3941).is_ok() && settings.listen_allowed(0).is_ok());
        assert!(settings.listen_allowed(80).is_err());
        assert!(settings.connect_allowed("127.0.0.1", 9).is_ok());
        assert!(settings.connect_allowed("broker", 1883).is_ok());
        assert!(settings.connect_allowed("broker", 1884).is_err());
    }
}
