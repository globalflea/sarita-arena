// Copyright (c) 2026 the Sarita project authors

//! What a run asks of a pack: the capabilities of the built-in packs and of descriptions, and the readiness probe of a
//! described protocol over TCP against a local listener.

mod common;

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::time::Duration;

use sarita_arena::lang::ast::ComponentKind::{Mock, Proxy, Uut};
use sarita_arena_live::packs::{
    Capabilities, Clients, HTTP, MQTT, Registry, SearchPath, Unsolicited,
};
use sarita_arena_live::process::UutProcess;
use sarita_arena_live::{LiveError, UutSpec};
use tokio::time::Instant;

use common::{temp_dir, write};

#[test]
fn http_has_a_probe_and_a_reset_and_its_settings_are_those_of_a_uut() {
    let http = HTTP.capabilities;
    assert_eq!(http.settings(Uut), ["ready", "reset", "events"]);
    assert!(http.settings(Mock).is_empty() && http.settings(Proxy).is_empty());
    assert!(http.probe().is_some() && http.reset().is_some());
    let path = Unsolicited::Path {
        setting: "events",
        default: "/events",
    };
    assert_eq!(http.unsolicited(), Some(path));
}

#[test]
fn mqtt_has_topics_and_neither_probe_nor_reset() {
    let mqtt = MQTT.capabilities;
    let settings = ["version", "commands", "events", "replies", "qos"];
    assert_eq!(mqtt.settings(Mock), settings);
    assert!(mqtt.settings(Uut).is_empty() && mqtt.settings(Proxy).is_empty());
    assert!(mqtt.probe().is_none() && mqtt.reset().is_none());
    let topic = Unsolicited::Topic {
        setting: "events",
        default: "arena/{name}/evt",
    };
    assert_eq!(mqtt.unsolicited(), Some(topic));
}

/// A registry with the descriptions `stream` (TCP, one kind of message), `datagrams` (UDP, several in a datagram) and
/// `asked` (TCP, request and answer).
fn described() -> Registry {
    let dir = temp_dir("capabilities");
    for (name, exchange) in [
        ("stream", "transport: tcp; message: M;"),
        ("datagrams", "transport: udp; message: M; datagram: [M];"),
        ("asked", "transport: tcp; request: M; response: M;"),
    ] {
        let text = format!(
            "protocol \"{name}\" {{ endian: big; bits: msb_first; {exchange} }}\nmessage M {{ x: u8 }}\n"
        );
        write(&dir, &format!("{name}/protocol.awire"), &text);
    }
    let mut registry = Registry::default();
    let path = SearchPath::new(&[dir], None, None);
    registry.add_descriptions(&path).unwrap();
    registry
}

fn of<'a>(registry: &'a Registry, name: &str) -> &'a dyn Capabilities {
    let pack = registry.find(name).unwrap().unwrap();
    pack.capabilities()
        .unwrap_or_else(|| panic!("{name} is valid"))
}

#[test]
fn a_description_has_a_probe_over_tcp_only_no_reset_and_its_own_messages() {
    let registry = described();
    for (name, probe, unsolicited) in [
        ("stream", true, Some(false)),
        ("datagrams", false, Some(true)),
        ("asked", true, None),
    ] {
        let pack = of(&registry, name);
        assert_eq!(pack.probe().is_some(), probe, "{name}");
        assert!(pack.reset().is_none(), "{name}");
        let message = unsolicited.map(|repeated| Unsolicited::Message {
            name: "M".into(),
            repeated,
        });
        assert_eq!(pack.unsolicited(), message, "{name}");
        assert_eq!(pack.settings(Uut), ["receiver", "bytes"]);
        assert_eq!(pack.settings(Mock), ["bytes"]);
        assert!(pack.settings(Proxy).is_empty());
    }
    let provides = &registry.find("stream").unwrap().unwrap().provides;
    assert_eq!(
        provides.readiness.as_deref(),
        Some("a connection accepted within `readyTimeout`")
    );
    assert_eq!(provides.reset, None);
}

/// Probes `127.0.0.1:port` as a unit of `stream`, for at most `limit`; how long it took too.
fn probe(port: u16, start: Option<&str>, limit: Duration) -> (Result<(), LiveError>, Duration) {
    let registry = described();
    let probe = of(&registry, "stream").probe().unwrap();
    let spec = UutSpec {
        name: "Unit".into(),
        url: format!("tcp://127.0.0.1:{port}"),
        protocol: "stream".into(),
        via: None,
        described: None,
        listen: None,
        receiver: None,
        capture_bytes: false,
        start: start.map(str::to_owned),
        cwd: None,
        env: BTreeMap::new(),
        ready: None,
        ready_timeout: limit,
        reset: None,
        events_path: String::new(),
        capture_logs: false,
        tls: None,
        control: Default::default(),
    };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let mut uut = UutProcess::new(spec, None);
        uut.start().unwrap();
        let clients = Clients::new().unwrap();
        let began = Instant::now();
        let result = probe.wait(&mut uut, &clients, began + limit).await;
        let took = began.elapsed();
        uut.stop().await;
        (result, took)
    })
}

/// A port that nothing listens on.
fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

#[test]
fn the_tcp_probe_succeeds_when_the_unit_accepts_a_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (result, _) = probe(port, None, Duration::from_secs(20));
    assert_eq!(result, Ok(()));
    // It was a real connection, closed without a byte.
    let (mut stream, _) = listener.accept().unwrap();
    let read = std::io::Read::read(&mut stream, &mut [0; 8]);
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
}

#[test]
fn the_tcp_probe_gives_up_at_ready_timeout_saying_what_it_tried() {
    let port = closed_port();
    let limit = Duration::from_millis(400);
    let (result, took) = probe(port, None, limit);
    assert!(took >= limit, "{took:?}");
    let text = result.unwrap_err().to_string();
    let start = format!("Unit did not become ready: connecting to tcp://127.0.0.1:{port}: ");
    assert!(text.starts_with(&start), "{text}");
    assert!(
        text.contains(" after 0.4 seconds; Arena did not start it"),
        "{text}"
    );
}

#[test]
#[cfg(unix)]
fn the_tcp_probe_ends_when_the_process_does() {
    let (result, took) = probe(
        closed_port(),
        Some("sh -c 'exit 3'"),
        Duration::from_secs(20),
    );
    let text = result.unwrap_err().to_string();
    assert!(text.contains("the process exited with status 3"), "{text}");
    assert!(took < Duration::from_secs(15), "{took:?}");
}
