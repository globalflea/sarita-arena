// Copyright (c) 2026 the Sarita project authors

//! A run's nodes as the built-in transports would have them: each node's `config { }` read with the environment's
//! own readers into the live crate's plan (HTTP listeners, MQTT bindings, real nodes), checked against the
//! adapter's allowlists, and the addresses `Ready` gives for `${Node.url}`.

use std::collections::BTreeMap;
use std::time::Duration;

use sarita_arena_adapter::{Failure, Node};
use sarita_arena_live::net::{self, ListenerSpec, LivePlan, MqttBinding, UutSpec};

use crate::options::Settings;
use crate::value::as_text;

/// The keys a node's config may have, by kind.
const MOCK_HTTP: [&str; 6] = [
    "listen",
    "template",
    "tlsCert",
    "tlsKey",
    "tlsClientCa",
    "tlsClientCertificate",
];
const MOCK_MQTT: [&str; 7] = [
    "mqtt", "template", "version", "qos", "commands", "events", "replies",
];
const REAL: [&str; 8] = [
    "url",
    "events",
    "ready",
    "readyTimeout",
    "reset",
    "tlsCa",
    "tlsCert",
    "tlsKey",
];

/// A real node's checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Real {
    /// Its base URL.
    pub(crate) url: String,
    /// `ready`: polled until 2xx.
    pub(crate) ready: Option<(String, String)>,
    /// How long `ready` is polled.
    pub(crate) ready_timeout: Duration,
    /// `reset`: called by `Reset`.
    pub(crate) reset: Option<(String, String)>,
    /// Arena starts its process after `Ready` (it asks with `AwaitNode`).
    pub(crate) awaited: bool,
    /// `tlsCa`, `tlsCert`, `tlsKey`: HTTPS to it (files on the adapter's machine).
    pub(crate) tls: Option<sarita_arena_live::net::ClientTls>,
}

/// The run's nodes, read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Nodes {
    /// What the built-in transports are started with.
    pub(crate) plan: LivePlanParts,
    /// Real nodes by name.
    pub(crate) reals: BTreeMap<String, Real>,
    /// MQTT mocks' addresses (`mqtt://host:port`, and `/<instance>` for a template's instance, as the built-in
    /// `${Device3.url}`).
    pub(crate) brokers: BTreeMap<String, String>,
}

/// The parts of a [`LivePlan`] this adapter fills.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LivePlanParts {
    /// HTTP listeners of mocks (a template's instances share one).
    pub(crate) listeners: Vec<ListenerSpec>,
    /// MQTT mock instances.
    pub(crate) mqtt: Vec<MqttBinding>,
    /// Real nodes reached over HTTP.
    pub(crate) uuts: Vec<UutSpec>,
}

impl LivePlanParts {
    /// The plan, with the listeners' ports as bound.
    pub(crate) fn plan(&self) -> LivePlan {
        LivePlan {
            listeners: self.listeners.clone(),
            mqtt: self.mqtt.clone(),
            described_mocks: Vec::new(),
            proxied: BTreeMap::new(),
            uuts: self.uuts.clone(),
            adapters: Vec::new(),
            urls: Default::default(),
        }
    }
}

/// Reads `nodes` (in `Configure`'s order).
pub(crate) fn read(nodes: &[Node], settings: &Settings) -> Result<Nodes, Failure> {
    let mut out = Nodes::default();
    for node in nodes {
        // Arena shows a failure as `failed: <node>: <reason>`.
        let fail = |why: String| Failure::new(&node.name, why);
        let text = |key: &str| node.config.get(key).and_then(as_text);
        let keys: &[&str] = if !node.is_mock() {
            &REAL
        } else if node.config.contains_key("mqtt") {
            &MOCK_MQTT
        } else {
            &MOCK_HTTP
        };
        if let Some(other) = node.config.keys().find(|k| !keys.contains(&k.as_str())) {
            return Err(fail(format!(
                "unknown config key '{other}' (this node takes: {})",
                keys.join(", ")
            )));
        }
        if !node.is_mock() {
            let real = real(node, settings).map_err(fail)?;
            out.plan.uuts.push(UutSpec {
                name: node.name.clone(),
                url: real.url.clone(),
                protocol: "http".into(),
                via: None,
                described: None,
                listen: None,
                receiver: None,
                capture_bytes: false,
                start: None,
                cwd: None,
                env: BTreeMap::new(),
                ready: None,
                ready_timeout: real.ready_timeout,
                reset: None,
                events_path: text("events").unwrap_or_else(|| "/events".into()),
                capture_logs: false,
                tls: real.tls.clone(),
                control: Default::default(),
            });
            out.reals.insert(node.name.clone(), real);
        } else if let Some(broker) = text("mqtt") {
            let properties: BTreeMap<String, String> = MOCK_MQTT
                .iter()
                .filter(|k| **k != "template")
                .filter_map(|k| Some(((*k).to_owned(), text(k)?)))
                .collect();
            let template = text("template");
            let binding =
                net::mqtt_binding(&node.name, template.as_deref(), properties, "").map_err(fail)?;
            settings
                .connect_allowed(&binding.host, binding.port)
                .map_err(|why| fail(format!("mqtt '{broker}': {why}")))?;
            let base = format!("mqtt://{}:{}", binding.host, binding.port);
            let address = match template {
                Some(_) => format!("{base}/{}", node.name),
                None => base,
            };
            out.brokers.insert(node.name.clone(), address);
            out.plan.mqtt.push(binding);
        } else {
            let listen = text("listen")
                .ok_or_else(|| fail("needs `listen` (an HTTP mock) or `mqtt`".into()))?;
            let (host, port) = net::listen_address(&listen).map_err(fail)?;
            settings
                .listen_allowed(port)
                .map_err(|why| fail(format!("listen '{listen}': {why}")))?;
            let tls = crate::tls::listener(&text).map_err(fail)?;
            crate::listeners::add_listener(
                &mut out.plan.listeners,
                node,
                host,
                port,
                text("template"),
                tls,
            )
            .map_err(fail)?;
        }
    }
    Ok(out)
}

fn real(node: &Node, settings: &Settings) -> Result<Real, String> {
    let text = |key: &str| node.config.get(key).and_then(as_text);
    let url = text("url").ok_or_else(|| "needs `url` (a real node)".to_owned())?;
    let (host, port) = authority(&url).ok_or_else(|| format!("invalid url '{url}'"))?;
    settings
        .connect_allowed(&host, port)
        .map_err(|why| format!("url '{url}': {why}"))?;
    let check = |key: &str| text(key).map(|t| net::endpoint(&t, key)).transpose();
    Ok(Real {
        url: url.trim_end_matches('/').to_owned(),
        ready: check("ready")?,
        ready_timeout: match text("readyTimeout") {
            Some(t) => net::duration(&t, "readyTimeout")?,
            None => Duration::from_secs(30),
        },
        reset: check("reset")?,
        awaited: node.awaited,
        tls: crate::tls::client(&text)?,
    })
}

/// `http://host:port/…` → host and port (80 or 443 by scheme when absent).
pub(crate) fn authority(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let hostport = rest.split(['/', '?', '#']).next()?;
    let hostport = hostport.rsplit_once('@').map_or(hostport, |(_, h)| h);
    if let Some(v6) = hostport.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None => default,
        };
        return Some((host.to_owned(), port));
    }
    match hostport.rsplit_once(':') {
        Some((host, port)) => Some((host.to_owned(), port.parse().ok()?)),
        None if !hostport.is_empty() => Some((hostport.to_owned(), default)),
        None => None,
    }
}

/// The addresses `Ready` gives each node: a mock's listener URL (with the advertised host, and the instance as
/// prefix for a template's instance), a real node's own URL, an MQTT mock's broker.
pub(crate) fn addresses(
    nodes: &Nodes,
    bound: &[(ListenerSpec, u16)],
    settings: &Settings,
) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for (spec, port) in bound {
        let host = settings
            .advertise
            .clone()
            .unwrap_or_else(|| spec.host.clone());
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };
        let base = format!("http://{host}:{port}");
        if let Some(single) = &spec.single {
            out.insert(single.clone(), vec![base.clone()]);
        }
        for instance in &spec.instances {
            out.insert(instance.clone(), vec![format!("{base}/{instance}")]);
        }
    }
    for (name, real) in &nodes.reals {
        out.insert(name.clone(), vec![real.url.clone()]);
    }
    for (name, broker) in &nodes.brokers {
        out.insert(name.clone(), vec![broker.clone()]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::authority;

    #[test]
    fn a_url_gives_its_host_and_port() {
        let a = |u| authority(u);
        assert_eq!(a("http://127.0.0.1:3931"), Some(("127.0.0.1".into(), 3931)));
        assert_eq!(a("http://shop/x"), Some(("shop".into(), 80)));
        assert_eq!(a("https://[::1]/"), Some(("::1".into(), 443)));
        assert_eq!(a("ftp://x"), None);
    }
}
