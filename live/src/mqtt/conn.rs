// Copyright (c) 2026 the Sarita project authors

//! One MQTT connection of a mock, for MQTT 5 or 3.1.1 (rumqttc's two clients behind one interface): connect
//! with a Last Will and subscribe (both awaited, with a time limit), poll the event loop in a task of its own, and
//! publish.

use std::time::Duration;

use rumqttc::v5::mqttbytes::v5::{LastWill as LastWill5, Packet as Packet5, PublishProperties};
use rumqttc::v5::{AsyncClient as Client5, Event as Event5, EventLoop as EventLoop5};
use rumqttc::{AsyncClient as Client3, Event as Event3, EventLoop as EventLoop3, Outgoing};

use crate::env::MqttBinding;

/// The time limit of connecting and of subscribing (Swift's 5 s connect timeout).
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// A command as received, for either version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Received {
    pub(crate) topic: String,
    pub(crate) payload: Vec<u8>,
    pub(crate) response_topic: Option<String>,
    pub(crate) correlation: Option<Vec<u8>>,
    pub(crate) user_properties: Vec<(String, String)>,
}

/// MQTT 5 properties of a publish (ignored by 3.1.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Properties {
    pub(crate) content_type: Option<String>,
    pub(crate) correlation: Option<Vec<u8>>,
    pub(crate) user: Vec<(String, String)>,
}

/// The publishing side of a connection.
#[derive(Debug, Clone)]
pub(crate) enum Publisher {
    V5(Client5),
    V3(Client3),
}

/// The polling side of a connection.
pub(crate) enum Poller {
    V5(Box<EventLoop5>),
    V3(Box<EventLoop3>),
}

/// What one poll gave.
pub(crate) enum Polled {
    Command(Received),
    Disconnected,
    Other,
}

fn qos5(level: u8) -> rumqttc::v5::mqttbytes::QoS {
    match level {
        0 => rumqttc::v5::mqttbytes::QoS::AtMostOnce,
        2 => rumqttc::v5::mqttbytes::QoS::ExactlyOnce,
        _ => rumqttc::v5::mqttbytes::QoS::AtLeastOnce,
    }
}

fn qos3(level: u8) -> rumqttc::QoS {
    match level {
        0 => rumqttc::QoS::AtMostOnce,
        2 => rumqttc::QoS::ExactlyOnce,
        _ => rumqttc::QoS::AtLeastOnce,
    }
}

/// Connects as `client_id` with a Last Will of `will` on the events topic, subscribes to the commands topic, and
/// returns once the broker acknowledged both.
pub(crate) async fn open(
    binding: &MqttBinding,
    client_id: String,
    will: Vec<u8>,
) -> Result<(Publisher, Poller), String> {
    let keep_alive = Duration::from_secs(30);
    let (publisher, mut poller) = if binding.version5 {
        let mut options = rumqttc::v5::MqttOptions::new(client_id, &binding.host, binding.port);
        options.set_connection_timeout(CONNECT_TIMEOUT.as_secs());
        options.set_clean_start(true);
        options.set_keep_alive(keep_alive);
        options.set_last_will(LastWill5::new(
            &binding.events,
            will,
            qos5(binding.qos),
            false,
            None,
        ));
        let (client, events) = Client5::new(options, 64);
        (Publisher::V5(client), Poller::V5(Box::new(events)))
    } else {
        let mut options = rumqttc::MqttOptions::new(client_id, &binding.host, binding.port);
        options.set_clean_session(true);
        options.set_keep_alive(keep_alive);
        options.set_last_will(rumqttc::LastWill::new(
            &binding.events,
            will,
            qos3(binding.qos),
            false,
        ));
        let (client, mut events) = Client3::new(options, 64);
        events
            .network_options
            .set_connection_timeout(CONNECT_TIMEOUT.as_secs());
        (Publisher::V3(client), Poller::V3(Box::new(events)))
    };
    let handshake = async {
        poller.until(|acked| acked.connected).await?;
        publisher.subscribe(&binding.commands, binding.qos).await?;
        poller.until(|acked| acked.subscribed).await
    };
    match tokio::time::timeout(CONNECT_TIMEOUT, handshake).await {
        Ok(Ok(())) => Ok((publisher, poller)),
        Ok(Err(error)) => Err(error),
        Err(_) => Err("timed out".into()),
    }
}

struct Acked {
    connected: bool,
    subscribed: bool,
}

impl Poller {
    async fn until(&mut self, done: impl Fn(&Acked) -> bool) -> Result<(), String> {
        loop {
            let acked = match self {
                Poller::V5(events) => match events.poll().await.map_err(|e| e.to_string())? {
                    Event5::Incoming(Packet5::ConnAck(_)) => Acked {
                        connected: true,
                        subscribed: false,
                    },
                    Event5::Incoming(Packet5::SubAck(_)) => Acked {
                        connected: true,
                        subscribed: true,
                    },
                    _ => Acked {
                        connected: false,
                        subscribed: false,
                    },
                },
                Poller::V3(events) => match events.poll().await.map_err(|e| e.to_string())? {
                    Event3::Incoming(rumqttc::Packet::ConnAck(_)) => Acked {
                        connected: true,
                        subscribed: false,
                    },
                    Event3::Incoming(rumqttc::Packet::SubAck(_)) => Acked {
                        connected: true,
                        subscribed: true,
                    },
                    _ => Acked {
                        connected: false,
                        subscribed: false,
                    },
                },
            };
            if done(&acked) {
                return Ok(());
            }
        }
    }

    /// The next event: a received publish, the end of a clean disconnect, or anything else.
    pub(crate) async fn next(&mut self) -> Result<Polled, String> {
        Ok(match self {
            Poller::V5(events) => match events.poll().await.map_err(|e| e.to_string())? {
                Event5::Incoming(Packet5::Publish(p)) => {
                    let props = p.properties.unwrap_or_default();
                    Polled::Command(Received {
                        topic: String::from_utf8_lossy(&p.topic).into_owned(),
                        payload: p.payload.to_vec(),
                        response_topic: props.response_topic,
                        correlation: props.correlation_data.map(|c| c.to_vec()),
                        user_properties: props.user_properties,
                    })
                }
                Event5::Outgoing(Outgoing::Disconnect) => Polled::Disconnected,
                _ => Polled::Other,
            },
            Poller::V3(events) => match events.poll().await.map_err(|e| e.to_string())? {
                Event3::Incoming(rumqttc::Packet::Publish(p)) => Polled::Command(Received {
                    topic: p.topic,
                    payload: p.payload.to_vec(),
                    response_topic: None,
                    correlation: None,
                    user_properties: Vec::new(),
                }),
                Event3::Outgoing(Outgoing::Disconnect) => Polled::Disconnected,
                _ => Polled::Other,
            },
        })
    }
}

impl Publisher {
    async fn subscribe(&self, filter: &str, qos: u8) -> Result<(), String> {
        match self {
            Publisher::V5(client) => client
                .subscribe(filter, qos5(qos))
                .await
                .map_err(|e| e.to_string()),
            Publisher::V3(client) => client
                .subscribe(filter, qos3(qos))
                .await
                .map_err(|e| e.to_string()),
        }
    }

    /// Publishes `payload` to `topic` (the properties only with MQTT 5).
    pub(crate) async fn publish(
        &self,
        topic: &str,
        qos: u8,
        payload: Vec<u8>,
        properties: Properties,
    ) -> Result<(), String> {
        match self {
            Publisher::V5(client) => {
                let properties = PublishProperties {
                    content_type: properties.content_type,
                    correlation_data: properties.correlation.map(Into::into),
                    user_properties: properties.user,
                    ..PublishProperties::default()
                };
                client
                    .publish_with_properties(topic, qos5(qos), false, payload, properties)
                    .await
                    .map_err(|e| e.to_string())
            }
            Publisher::V3(client) => client
                .publish(topic, qos3(qos), false, payload)
                .await
                .map_err(|e| e.to_string()),
        }
    }

    /// Queues a clean DISCONNECT (no Last Will).
    pub(crate) async fn disconnect(&self) -> Result<(), String> {
        match self {
            Publisher::V5(client) => client.disconnect().await.map_err(|e| e.to_string()),
            Publisher::V3(client) => client.disconnect().await.map_err(|e| e.to_string()),
        }
    }
}
