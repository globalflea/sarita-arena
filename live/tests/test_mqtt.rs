// Copyright (c) 2026 the Sarita project authors

//! Mocks over MQTT (Swift `MQTTTests.mockOverMQTT`, `LiveFaultTests.disconnectMQTT`). They need a broker on
//! 127.0.0.1:1883 and are skipped, with a message, without one.

#![cfg(feature = "mqtt")]

mod common;

use std::thread;
use std::time::Duration;

use rumqttc::v5::mqttbytes::QoS;
use rumqttc::v5::mqttbytes::v5::{Packet, PublishProperties};
use rumqttc::v5::{AsyncClient, Event, MqttOptions};
use sarita_arena_live::ReservedPorts;

use common::{broker_available, environment, failures, millis, plan, run, temp_dir, write};

const STORE: &str = r#"rule Store { when request.method == "POST" && MatchPath(request.path, "/devices/{id}/store") then
    Respond(202, { "device": self.id, "bay": request.body.bay }); Complete(); }"#;

fn prefix(label: &str) -> String {
    let dir = temp_dir(label);
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    name.chars().rev().take(8).collect()
}

/// A received message: topic, payload, user properties, correlation data.
type Seen = (String, String, Vec<(String, String)>, Option<Vec<u8>>);

/// Subscribes to `filter`, runs `act`, and collects what arrives for `wait`.
fn listen(
    filter: &str,
    wait: Duration,
    act: impl FnOnce(&tokio::runtime::Runtime, &AsyncClient),
) -> Vec<Seen> {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mut options = MqttOptions::new(
        format!("arena-test-{}", prefix("client")),
        "127.0.0.1",
        1883,
    );
    options.set_keep_alive(Duration::from_secs(10));
    let (client, mut events) = AsyncClient::new(options, 16);
    let filter = filter.to_owned();
    let collector = runtime.spawn(async move {
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + wait;
        while let Ok(Ok(event)) = tokio::time::timeout_at(deadline, events.poll()).await {
            if let Event::Incoming(Packet::Publish(p)) = event {
                let props = p.properties.unwrap_or_default();
                seen.push((
                    String::from_utf8_lossy(&p.topic).into_owned(),
                    String::from_utf8_lossy(&p.payload).into_owned(),
                    props.user_properties,
                    props.correlation_data.map(|c| c.to_vec()),
                ));
            }
        }
        seen
    });
    runtime
        .block_on(client.subscribe(filter, QoS::AtLeastOnce))
        .unwrap();
    thread::sleep(Duration::from_millis(200));
    act(&runtime, &client);
    let seen = runtime.block_on(collector).unwrap();
    let _ = runtime.block_on(client.disconnect());
    seen
}

#[test]
fn a_mock_answers_over_mqtt_5_and_3_1_1_with_the_path_from_the_topic() {
    if !broker_available() {
        eprintln!("skipped: no MQTT broker on 127.0.0.1:1883");
        return;
    }
    for version in ["5", "3"] {
        let dir = temp_dir("mqtt-mock");
        let rules = write(&dir, "d.grl", STORE);
        let plan = plan(
            &dir,
            &format!(
                r#"scenario "S" {{
    topology {{ node Service: "uut"; mock Dev[1..2]: "{}"; }}
    rule R agenda "Init" {{ at 0ms then
        expect delivery Service -> Dev2: POST "/devices/{{id}}/store" where body.bay == 7 times 1 within 1500ms;
    }}
}}"#,
                rules.display()
            ),
        );
        let p = prefix("mqtt");
        let env = environment(
            &dir,
            &format!(
                r#"environment "t" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; }}
    mock Dev[*] {{ protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; version: {version}; commands: "{p}/{{name}}/cmd/#"; replies: "{p}/{{name}}/reply"; }} }}"#
            ),
        );
        let live = thread::spawn(move || run(&plan, &env, millis(2000), &ReservedPorts::default()));
        thread::sleep(Duration::from_millis(400));
        let v5 = version == "5";
        let reply_topic = if v5 {
            format!("{p}/test/replies")
        } else {
            format!("{p}/Dev2/reply")
        };
        let seen = listen(&reply_topic, Duration::from_secs(2), |runtime, client| {
            let topic = format!("{p}/Dev2/cmd/devices/2/store");
            if v5 {
                let props = PublishProperties {
                    response_topic: Some(reply_topic.clone()),
                    correlation_data: Some("c-1".into()),
                    ..Default::default()
                };
                runtime
                    .block_on(client.publish_with_properties(
                        topic,
                        QoS::AtLeastOnce,
                        false,
                        r#"{"bay": 7}"#,
                        props,
                    ))
                    .unwrap();
            } else {
                runtime
                    .block_on(client.publish(
                        topic,
                        QoS::AtLeastOnce,
                        false,
                        r#"{"bay": 7, "correlationId": "c-1"}"#,
                    ))
                    .unwrap();
            }
        });
        let outcome = live.join().unwrap();
        let (_, text, user, correlation) = seen
            .first()
            .cloned()
            .unwrap_or_else(|| panic!("version {version}: no reply"));
        if v5 {
            assert_eq!(text, r#"{"bay":7,"device":"Dev2"}"#);
            assert!(user.contains(&("status".to_owned(), "202".to_owned())));
            assert_eq!(correlation.as_deref(), Some(&b"c-1"[..]));
        } else {
            assert_eq!(
                text,
                r#"{"body":{"bay":7,"device":"Dev2"},"correlationId":"c-1","status":202}"#
            );
        }
        assert!(
            outcome.report.is_success,
            "version {version}: {:?}",
            failures(&outcome)
        );
    }
}

#[test]
fn a_disconnected_mqtt_mocks_last_will_reaches_the_broker_and_it_answers_again_afterwards() {
    if !broker_available() {
        eprintln!("skipped: no MQTT broker on 127.0.0.1:1883");
        return;
    }
    let dir = temp_dir("mqtt-will");
    let rules = write(
        &dir,
        "d.grl",
        r#"rule Store { when request.method == "POST" then Respond(202, { "device": self.id }); Complete(); }"#,
    );
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Service: "uut"; mock Dev[1..2]: "{}"; }}
    rule R agenda "Init" {{ at 300ms then chaos disconnect Dev1 for 400ms; }} }}"#,
            rules.display()
        ),
    );
    let p = prefix("will");
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ uut Service {{ protocol: "http"; url: "http://127.0.0.1:1"; }}
    mock Dev[*] {{ protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; commands: "{p}/{{name}}/cmd/#"; events: "{p}/{{name}}/evt"; }} }}"#
        ),
    );
    let live = thread::spawn(move || run(&plan, &env, millis(1800), &ReservedPorts::default()));
    let seen = listen(
        &format!("{p}/#"),
        Duration::from_millis(2500),
        |runtime, client| {
            thread::sleep(Duration::from_millis(1000));
            let props = PublishProperties {
                response_topic: Some(format!("{p}/test/reply")),
                ..Default::default()
            };
            runtime
                .block_on(client.publish_with_properties(
                    format!("{p}/Dev1/cmd/store"),
                    QoS::AtLeastOnce,
                    false,
                    "{}",
                    props,
                ))
                .unwrap();
        },
    );
    let outcome = live.join().unwrap();
    let will = seen
        .iter()
        .any(|(t, text, _, _)| *t == format!("{p}/Dev1/evt") && text.contains("OFFLINE"));
    let answered = seen.iter().any(|(t, _, user, _)| {
        *t == format!("{p}/test/reply") && user.contains(&("status".into(), "202".into()))
    });
    assert!(will, "no Last Will: {seen:?}");
    assert!(answered, "no 202 after the reconnect: {seen:?}");
    assert!(outcome.report.is_success, "{:?}", failures(&outcome));
}

#[test]
fn a_broker_that_is_down_is_a_clear_error_within_bounded_time() {
    let dir = temp_dir("mqtt-down");
    let rules = write(&dir, "d.grl", STORE);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "S" {{ topology {{ node Service: "uut"; mock Dev: "{}"; }} }}"#,
            rules.display()
        ),
    );
    // Port 9 (discard) is closed on test machines: the connection is refused.
    let env = environment(
        &dir,
        r#"environment "t" { uut Service { protocol: "http"; url: "http://127.0.0.1:1"; } mock Dev { protocol: "mqtt"; url: "mqtt://127.0.0.1:9"; } }"#,
    );
    let runtime = sarita_arena_live::LiveRuntime::new().unwrap();
    let started = std::time::Instant::now();
    let settings = sarita_arena_live::LiveSettings {
        seed: 1,
        max_duration: millis(500),
    };
    let error = sarita_arena_live::run_live(
        &runtime,
        &plan,
        &env,
        settings,
        None,
        &ReservedPorts::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("MQTT mock Dev could not connect to 127.0.0.1:9:"),
        "{error}"
    );
    assert!(started.elapsed() < Duration::from_secs(7));
}
