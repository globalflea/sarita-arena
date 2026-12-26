// Copyright (c) 2026 the Sarita project authors

//! MQTT mocks (Swift `MQTTMockClient`): one client per mock instance. Commands are handed to the run in arrival
//! order; each answer is published when the mock gives it, to the command's MQTT 5 response topic with its
//! correlation data and a `status` user property, otherwise to `replies` as `{status, body, correlationId}`.
//! `chaos disconnect` drops the connection without DISCONNECT (the broker publishes the Last Will) and connects
//! again when it ends.

mod conn;

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

use sarita_arena::run::{Inbound, Message};
use sarita_arena::value::Value;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

use self::conn::{Polled, Properties, Publisher, Received};
use crate::bridge::{Command, Incoming, MockReply, Reply};
use crate::env::{MqttBinding, topic_path};
use crate::{LiveError, body};

/// Where the answer to one command goes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReplyRoute {
    pub(crate) instance: String,
    pub(crate) topic: String,
    pub(crate) correlation: Option<Vec<u8>>,
    pub(crate) correlation_id: Option<Value>,
}

/// One mock instance's MQTT client.
pub(crate) struct MqttMock {
    pub(crate) binding: MqttBinding,
    connection: Option<(Publisher, JoinHandle<()>)>,
    commands: UnboundedSender<Command>,
    inbox: UnboundedSender<Inbound>,
}

/// `{type, source, payload}` as canonical JSON.
fn envelope(event_type: &str, source: &str, payload: Value) -> Vec<u8> {
    let fields = [
        ("type".to_owned(), Value::String(event_type.to_owned())),
        ("source".to_owned(), Value::String(source.to_owned())),
        ("payload".to_owned(), payload),
    ];
    Value::Object(fields.into()).canonical_json().into_bytes()
}

/// `arena-Device1-1a2b3c4d`: a fresh id per connection (the random keys of the standard hasher, no extra crate).
fn client_id(instance: &str) -> String {
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    format!("arena-{instance}-{:08x}", random & 0xffff_ffff)
}

impl MqttMock {
    /// Connects (Last Will on the events topic) and subscribes to the commands topic.
    pub(crate) async fn connect(
        binding: MqttBinding,
        commands: UnboundedSender<Command>,
        inbox: UnboundedSender<Inbound>,
    ) -> Result<MqttMock, LiveError> {
        let mut mock = MqttMock {
            binding,
            connection: None,
            commands,
            inbox,
        };
        mock.open().await.map_err(|why| {
            let b = &mock.binding;
            LiveError::Mqtt(b.instance.clone(), format!("{}:{}: {why}", b.host, b.port))
        })?;
        Ok(mock)
    }

    async fn open(&mut self) -> Result<(), String> {
        let b = &self.binding;
        let will = envelope("OFFLINE", &b.instance, Value::Null);
        let (publisher, mut poller) = conn::open(b, client_id(&b.instance), will).await?;
        let (binding, commands, inbox) = (b.clone(), self.commands.clone(), self.inbox.clone());
        let task = tokio::spawn(async move {
            loop {
                match poller.next().await {
                    Ok(Polled::Command(received)) => {
                        if let Some(incoming) = command(&binding, received) {
                            let _ = commands.send(Command::Incoming(incoming));
                        }
                    }
                    Ok(Polled::Disconnected) => break,
                    Ok(Polled::Other) => {}
                    Err(error) => {
                        let message =
                            format!("MQTT connection of {} failed: {error}", binding.instance);
                        let source = binding.instance.clone();
                        let _ = inbox.send(Inbound::Error { source, message });
                        break;
                    }
                }
            }
        });
        self.connection = Some((publisher, task));
        Ok(())
    }

    /// The publisher of the current connection, if connected.
    pub(crate) fn publisher(&self) -> Option<Publisher> {
        self.connection.as_ref().map(|(p, _)| p.clone())
    }

    /// `chaos disconnect`: closes the connection without DISCONNECT, so the broker publishes the Last Will.
    pub(crate) async fn drop_connection(&mut self) {
        if let Some((_, task)) = self.connection.take() {
            task.abort();
            let _ = task.await;
        }
    }

    /// The end of `chaos disconnect`: a new connection (and Last Will), subscribed again.
    pub(crate) async fn reconnect(&mut self) {
        if self.connection.is_some() {
            return;
        }
        if let Err(error) = self.open().await {
            let b = &self.binding;
            let message = LiveError::Mqtt(
                b.instance.clone(),
                format!("{}:{}: {error}", b.host, b.port),
            );
            let source = b.instance.clone();
            let _ = self.inbox.send(Inbound::Error {
                source,
                message: message.to_string(),
            });
        }
    }

    /// Disconnects cleanly (no Last Will); returns a problem to report, if any.
    pub(crate) async fn stop(mut self) -> Option<String> {
        let (publisher, mut task) = self.connection.take()?;
        if task.is_finished() {
            // The connection already failed (and was reported): nothing to close.
            return None;
        }
        let mut problem = publisher
            .disconnect()
            .await
            .err()
            .map(|e| format!("MQTT disconnect of {}: {e}", self.binding.instance));
        if tokio::time::timeout(Duration::from_secs(2), &mut task)
            .await
            .is_err()
        {
            task.abort();
            let note = format!("MQTT shutdown of {}: timed out", self.binding.instance);
            problem = Some(problem.map_or(note.clone(), |p| format!("{p}; {note}")));
        }
        problem
    }
}

/// A received message as a request to the mock: the path is what the commands filter's `#` matched; MQTT 5 user
/// properties `method` and `source` set those, others become headers, as does the topic (`mqtt-topic`).
fn command(binding: &MqttBinding, received: Received) -> Option<Incoming> {
    // The mock's own events and replies are never commands, even when the commands filter matches them.
    if received.topic == binding.events || binding.replies.as_deref() == Some(&received.topic) {
        return None;
    }
    let path = topic_path(&received.topic, &binding.commands)?;
    let mut method = "POST".to_owned();
    let mut source = binding.default_source.clone();
    let mut headers = BTreeMap::from([("mqtt-topic".to_owned(), received.topic.clone())]);
    for (key, value) in received.user_properties {
        match key.to_lowercase().as_str() {
            "method" => method = value.to_uppercase(),
            "source" => source = value,
            lower => {
                headers.insert(lower.to_owned(), value);
            }
        }
    }
    let body = body::decode(&received.payload);
    let correlation_id = match &body {
        Value::Object(fields) => fields.get("correlationId").cloned(),
        _ => None,
    };
    let route = received
        .response_topic
        .or_else(|| binding.replies.clone())
        .map(|topic| ReplyRoute {
            instance: binding.instance.clone(),
            topic,
            correlation: received.correlation,
            correlation_id,
        });
    Some(Incoming {
        source,
        target: binding.instance.clone(),
        method,
        path,
        headers,
        body,
        reply: Reply::Mqtt(route),
        tls: Value::Null,
        source_time: None,
    })
}

/// Publishes a mock's answer to a command.
pub(crate) async fn publish_reply(
    publisher: Publisher,
    binding: MqttBinding,
    reply: MockReply,
    route: ReplyRoute,
) -> Result<(), String> {
    let (payload, properties) = if binding.version5 {
        let (text, content_type) = body::encode(&reply.body);
        let properties = Properties {
            content_type: content_type.map(str::to_owned),
            correlation: route.correlation,
            user: vec![("status".to_owned(), reply.status.to_string())],
        };
        (text.into_bytes(), properties)
    } else {
        let mut fields = BTreeMap::from([
            ("status".to_owned(), Value::Integer(reply.status)),
            ("body".to_owned(), reply.body),
        ]);
        if let Some(id) = route.correlation_id {
            fields.insert("correlationId".to_owned(), id);
        }
        let text = Value::Object(fields.into_iter().collect()).canonical_json();
        (text.into_bytes(), Properties::default())
    };
    publisher
        .publish(&route.topic, binding.qos, payload, properties)
        .await
        .map_err(|e| format!("could not publish a reply to {}: {e}", route.topic))
}

/// Publishes a mock's `Send` to its events topic.
pub(crate) async fn publish_event(
    publisher: Publisher,
    binding: MqttBinding,
    message: Message,
) -> Result<(), String> {
    let payload = envelope(&message.event_type, &message.source, message.payload);
    let properties = Properties {
        content_type: binding.version5.then(|| "application/json".to_owned()),
        ..Properties::default()
    };
    publisher
        .publish(&binding.events, binding.qos, payload, properties)
        .await
        .map_err(|e| {
            format!(
                "could not publish {} to {}: {e}",
                message.event_type, binding.events
            )
        })
}
