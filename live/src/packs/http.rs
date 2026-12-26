// Copyright (c) 2026 the Sarita project authors

//! What the built-in `http` pack does for a run: `ready` and `reset` are requests of the unit under test, answered 2xx
//! (`process/ready.rs`), and `events` is the path that mocks' messages are posted to.

use sarita_arena::lang::ast::ComponentKind;
use tokio::time::Instant;

use super::{Capabilities, Pending, Probe, Reset, Unsolicited};
use crate::LiveError;
use crate::process::UutProcess;

/// The path that receives mocks' messages when a uut has no `events`.
pub(crate) const EVENTS: &str = "/events";

/// The capabilities of `http`.
#[derive(Debug)]
pub(super) struct Http;

impl Capabilities for Http {
    fn settings(&self, kind: ComponentKind) -> &'static [&'static str] {
        match kind {
            ComponentKind::Uut => &["ready", "reset", "events"],
            _ => &[],
        }
    }

    fn probe(&self) -> Option<&dyn Probe> {
        Some(self)
    }

    fn reset(&self) -> Option<&dyn Reset> {
        Some(self)
    }

    fn unsolicited(&self) -> Option<Unsolicited> {
        Some(Unsolicited::Path {
            setting: "events",
            default: EVENTS,
        })
    }
}

impl Probe for Http {
    fn text(&self) -> String {
        "`ready`: a request answered 2xx".to_owned()
    }

    fn wait<'a>(
        &'a self,
        uut: &'a mut UutProcess,
        clients: &'a Clients,
        deadline: Instant,
    ) -> Pending<'a> {
        Box::pin(clients.ready(uut, deadline))
    }
}

impl Reset for Http {
    fn text(&self) -> String {
        "`reset`: a request answered 2xx".to_owned()
    }

    fn reset<'a>(&'a self, uut: &'a UutProcess, clients: &'a Clients) -> Pending<'a> {
        Box::pin(clients.reset(uut))
    }
}

/// The HTTP clients of `ready` checks (a fresh connection per attempt) and `reset` calls, made once for the real nodes
/// of a run or a suite.
#[cfg(feature = "http")]
#[derive(Debug)]
pub struct Clients {
    http: reqwest::Client,
    probe: reqwest::Client,
}

#[cfg(feature = "http")]
impl Clients {
    /// The clients.
    ///
    /// # Errors
    /// A client that cannot be built.
    pub fn new() -> Result<Clients, LiveError> {
        let client = |pooled| {
            crate::http_out::client(std::time::Duration::from_secs(5), pooled)
                .map_err(LiveError::Runtime)
        };
        Ok(Clients {
            http: client(true)?,
            probe: client(false)?,
        })
    }

    /// The client for `uut`: the shared one, or one with its `tls { }` settings.
    fn for_uut(
        uut: &UutProcess,
        shared: &reqwest::Client,
        pooled: bool,
    ) -> Result<reqwest::Client, LiveError> {
        match &uut.spec().tls {
            None => Ok(shared.clone()),
            Some(tls) => {
                crate::http_out::client_with(std::time::Duration::from_secs(5), pooled, Some(tls))
                    .map_err(LiveError::Runtime)
            }
        }
    }

    async fn ready(&self, uut: &mut UutProcess, deadline: Instant) -> Result<(), LiveError> {
        let probe = Self::for_uut(uut, &self.probe, false)?;
        uut.wait_until_ready_by(&probe, deadline).await
    }

    async fn reset(&self, uut: &UutProcess) -> Result<(), LiveError> {
        let http = Self::for_uut(uut, &self.http, true)?;
        uut.reset(&http).await
    }
}

/// Without HTTP there are no clients: a node that has a check is refused (the environment was already refused when it
/// was resolved; this covers specs built by hand).
#[cfg(not(feature = "http"))]
#[derive(Debug)]
pub struct Clients;

#[cfg(not(feature = "http"))]
impl Clients {
    /// Nothing, in this build.
    ///
    /// # Errors
    /// None in this build.
    pub fn new() -> Result<Clients, LiveError> {
        Ok(Clients)
    }

    async fn ready(&self, uut: &mut UutProcess, _deadline: Instant) -> Result<(), LiveError> {
        Self::refuse(uut, uut.spec().ready.is_some(), "its `ready` check")
    }

    async fn reset(&self, uut: &UutProcess) -> Result<(), LiveError> {
        Self::refuse(uut, uut.spec().reset.is_some(), "its `reset` call")
    }

    fn refuse(uut: &UutProcess, has: bool, what: &str) -> Result<(), LiveError> {
        if !has {
            return Ok(());
        }
        Err(LiveError::NotInBuild {
            subject: format!("uut {} ({what})", uut.spec().name),
            protocol: "HTTP",
            feature: "http",
        })
    }
}
