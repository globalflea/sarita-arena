// Copyright (c) 2026 the Sarita project authors

//! The sockets on which units under test reach a run's mocks and proxies, bound before anything is started, and those on
//! port 0 kept for a whole suite.

use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpListener, UdpSocket};

use crate::LiveError;
use crate::env::{BoundPorts, EnvironmentFile, LivePlan};

/// A bound socket.
#[derive(Debug)]
#[cfg_attr(not(feature = "wire"), allow(dead_code))]
pub(crate) enum Bound {
    /// It accepts connections.
    Tcp(TcpListener),
    /// It receives datagrams.
    Udp(UdpSocket),
}

impl Bound {
    /// Binds `port` of `host`, over TCP or UDP.
    fn new(tcp: bool, host: &str, port: u16) -> Result<Bound, LiveError> {
        let bound = if tcp {
            TcpListener::bind((host, port)).map(Bound::Tcp)
        } else {
            UdpSocket::bind((host, port)).map(Bound::Udp)
        };
        bound.map_err(|e| LiveError::Listen(format!("{host}:{port}"), e.to_string()))
    }

    fn address(&self) -> Option<SocketAddr> {
        match self {
            Bound::Tcp(listener) => listener.local_addr().ok(),
            Bound::Udp(socket) => socket.local_addr().ok(),
        }
    }

    fn port(&self) -> Option<u16> {
        self.address().map(|a| a.port())
    }

    fn try_clone(&self) -> std::io::Result<Bound> {
        match self {
            Bound::Tcp(listener) => listener.try_clone().map(Bound::Tcp),
            Bound::Udp(socket) => socket.try_clone().map(Bound::Udp),
        }
    }
}

/// Listeners on port 0 kept bound for a whole suite, so `${Mock.url}` is the same for every scenario (a suite
/// starts the UUT once). Listeners on a fixed port are bound per scenario, as in Swift.
#[derive(Debug, Default)]
pub struct ReservedPorts(BTreeMap<String, Bound>);

/// The sockets of one run.
#[derive(Debug, Default)]
pub(crate) struct Sockets {
    /// For the plan's listeners, in order.
    pub(crate) listeners: Vec<TcpListener>,
    /// For the plan's mocks with a described protocol, in order.
    pub(crate) described: Vec<Bound>,
    /// The ports they were given.
    pub(crate) ports: BoundPorts,
}

impl Sockets {
    /// `mock Panel listens on 0.0.0.0:3911: reachable from other machines`, for each mock and proxy of `plan` that is not
    /// bound to a loopback address. What counts is the address bound, so a host name counts by what it resolved to.
    pub(crate) fn reachable(&self, plan: &LivePlan) -> Vec<String> {
        let listeners = plan.listeners.iter().zip(&self.listeners);
        let listeners = listeners.map(|(spec, l)| (&spec.key, &spec.host, l.local_addr().ok()));
        let described = plan.described_mocks.iter().zip(&self.described);
        let described = described.map(|(mock, b)| (&mock.key, &mock.host, b.address()));
        let line = |(key, host, address): (&String, &String, Option<SocketAddr>)| {
            let address = address.filter(|a| !a.ip().to_canonical().is_loopback())?;
            let host = if host.contains(':') {
                format!("[{host}]") // IPv6
            } else {
                host.clone()
            };
            let port = address.port();
            Some(format!(
                "{key} listens on {host}:{port}: reachable from other machines"
            ))
        };
        listeners.chain(described).filter_map(line).collect()
    }
}

impl ReservedPorts {
    /// Binds every `listen` of `file` that asks for port 0.
    pub fn reserve(file: &EnvironmentFile) -> Result<ReservedPorts, LiveError> {
        let mut reserved = BTreeMap::new();
        for spec in crate::env::listen_specs(file)? {
            if spec.port == 0 {
                reserved.insert(spec.key, Bound::new(true, &spec.host, 0)?);
            }
        }
        for mock in crate::env::described_mocks(file)? {
            if mock.port == 0 {
                let tcp = mock.described.over_tcp();
                reserved.insert(mock.key, Bound::new(tcp, &mock.host, 0)?);
            }
        }
        Ok(ReservedPorts(reserved))
    }

    /// The ports they were given, by listener key.
    pub fn ports(&self) -> BoundPorts {
        let ports = self.0.iter();
        BoundPorts(
            ports
                .filter_map(|(key, bound)| Some((key.clone(), bound.port()?)))
                .collect(),
        )
    }

    /// Binds everything that `plan` listens on, unless it is reserved.
    pub(crate) fn bind(&self, plan: &LivePlan) -> Result<Sockets, LiveError> {
        let mut sockets = Sockets::default();
        for spec in &plan.listeners {
            let bound = self.bound(&spec.key, true, (&spec.host, spec.port), &mut sockets.ports)?;
            if let Bound::Tcp(listener) = bound {
                sockets.listeners.push(listener);
            }
        }
        for mock in &plan.described_mocks {
            let (tcp, at) = (mock.described.over_tcp(), (mock.host.as_str(), mock.port));
            let bound = self.bound(&mock.key, tcp, at, &mut sockets.ports)?;
            sockets.described.push(bound);
        }
        Ok(sockets)
    }

    fn bound(
        &self,
        key: &str,
        tcp: bool,
        (host, port): (&str, u16),
        ports: &mut BoundPorts,
    ) -> Result<Bound, LiveError> {
        let bound = match self.0.get(key) {
            Some(reserved) => reserved
                .try_clone()
                .map_err(|e| LiveError::Listen(format!("{host}:{port}"), e.to_string()))?,
            None => Bound::new(tcp, host, port)?,
        };
        ports.0.insert(key.to_owned(), bound.port().unwrap_or(port));
        Ok(bound)
    }
}
