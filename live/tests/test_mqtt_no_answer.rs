// Copyright (c) 2026 the Sarita project authors

//! `NoAnswer()` and `CloseConnection()` on a mock served over MQTT: MQTT has no
//! connection per request to close, so both mean "no reply is published", now and at the end of the run (no 503-like
//! reply either). Needs a broker on 127.0.0.1:1883 (skipped without one).

#![cfg(feature = "mqtt")]

mod common;

use std::thread;
use std::time::Duration;

use common::{broker_available, environment, millis, plan, run, temp_dir, write};
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use sarita_arena_live::ReservedPorts;

#[test]
fn over_mqtt_no_answer_and_close_connection_publish_no_reply() {
    if !broker_available() {
        eprintln!("skipped: no MQTT broker on 127.0.0.1:1883");
        return;
    }
    let dir = temp_dir("mqtt-no-answer");
    let p: String = dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .chars()
        .rev()
        .take(8)
        .collect();
    let rules = write(
        &dir,
        "d.grl",
        r#"rule Hold { when request.body.n == 1 then NoAnswer(); Complete(); }
rule Close { when request.body.n == 2 then CloseConnection(); Complete(); }
rule Answer { when request.body.n == 3 then Respond(200, { "n": 3 }); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Service: "uut"; mock Panel: "{}"; }} }}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; }}
    mock Panel {{ protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; version: 3; commands: "{p}/cmd/#"; replies: "{p}/reply"; }} }}"#
        ),
    );
    let live = thread::spawn(move || run(&plan, &env, millis(1500), &ReservedPorts::default()));
    thread::sleep(Duration::from_millis(400));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let seen = runtime.block_on(async {
        let options = MqttOptions::new(format!("arena-test-{p}"), "127.0.0.1", 1883);
        let (client, mut events) = AsyncClient::new(options, 16);
        client
            .subscribe(format!("{p}/reply"), QoS::AtLeastOnce)
            .await
            .unwrap();
        for n in 1..=3 {
            let body = format!(r#"{{"n": {n}, "correlationId": "c-{n}"}}"#);
            client
                .publish(format!("{p}/cmd/task"), QoS::AtLeastOnce, false, body)
                .await
                .unwrap();
        }
        let mut seen = Vec::new();
        // Past the end of the run (1.5 s): nothing is published for 1 and 2 then either.
        let deadline = tokio::time::Instant::now() + Duration::from_millis(2500);
        while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, events.poll()).await {
            if let Event::Incoming(Packet::Publish(publish)) = event {
                seen.push(String::from_utf8_lossy(&publish.payload).into_owned());
            }
        }
        let _ = client.disconnect().await;
        seen
    });
    let outcome = live.join().unwrap();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains(r#""correlationId":"c-3""#), "{seen:?}");
    assert_eq!(
        outcome
            .frames
            .iter()
            .filter(|f| f.event_type == "NO_ANSWER")
            .count(),
        1
    );
}
