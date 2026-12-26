// Copyright (c) 2026 the Sarita project authors

//! MQTT as a transport: one client per MQTT mock instance. Commands arrive as requests to the mock; its answers and
//! its `Send`s are published here, in the order the run produced them (rumqttc only queues them; Swift published
//! each from a task of its own, so two could overtake each other). `chaos disconnect` drops a client's connection
//! (the broker publishes its Last Will) and connects again when it ends.

use std::collections::BTreeMap;
use std::time::Duration;

use sarita_arena::run::{Inbound, Message};
use tokio::sync::mpsc::UnboundedSender;

use super::{BoxFuture, Outlet, Transport};
use crate::LiveError;
use crate::bridge::{Command, MockReply, Reply};
use crate::env::LivePlan;
use crate::mqtt::{self, MqttMock, ReplyRoute};

/// The MQTT share of one run, by mock instance.
pub(crate) struct MqttTransport {
    clients: BTreeMap<String, MqttMock>,
}

impl MqttTransport {
    /// Connects a client for every MQTT mock instance of `plan`, one after another. On an error, the clients
    /// already connected are stopped.
    pub(crate) async fn connect<F: FnMut(&str) + ?Sized>(
        plan: &LivePlan,
        commands: &UnboundedSender<Command>,
        inbox: &UnboundedSender<Inbound>,
        say: &mut F,
    ) -> Result<MqttTransport, LiveError> {
        let mut clients = BTreeMap::new();
        for binding in &plan.mqtt {
            let (instance, filter) = (binding.instance.clone(), binding.commands.clone());
            let shown = format!("{instance} on {}:{} ({filter})", binding.host, binding.port);
            match MqttMock::connect(binding.clone(), commands.clone(), inbox.clone()).await {
                Ok(client) => {
                    clients.insert(instance, client);
                    say(&format!("   • MQTT mock:       {shown}"));
                }
                Err(error) => {
                    for (_, client) in clients {
                        let _ = client.stop().await;
                    }
                    return Err(error);
                }
            }
        }
        Ok(MqttTransport { clients })
    }

    async fn publish_reply(&mut self, answer: MockReply, route: ReplyRoute, out: &Outlet) {
        let Some(client) = self.clients.get(&route.instance) else {
            return;
        };
        let (binding, publisher) = (client.binding.clone(), client.publisher());
        let (source, topic) = (route.instance.clone(), route.topic.clone());
        let result = match publisher {
            Some(p) => in_time(mqtt::publish_reply(p, binding, answer, route)).await,
            None => Err(format!(
                "could not publish a reply to {topic}: not connected"
            )),
        };
        if let Err(message) = result {
            out.error(source, message);
        }
    }
}

impl Transport for MqttTransport {
    fn hosts(&self, node: &str) -> bool {
        self.clients.contains_key(node)
    }

    fn reaches(&self, _node: &str) -> bool {
        false
    }

    fn answers(&self, reply: &Reply) -> bool {
        matches!(reply, Reply::Mqtt(_))
    }

    fn deliver<'a>(&'a mut self, message: Message, out: &'a mut Outlet) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Some(client) = self.clients.get(&message.source) else {
                return;
            };
            let (binding, publisher) = (client.binding.clone(), client.publisher());
            let source = message.source.clone();
            let result = match publisher {
                Some(p) => in_time(mqtt::publish_event(p, binding.clone(), message)).await,
                None => Err(format!(
                    "{} is not connected to its broker",
                    binding.instance
                )),
            };
            if let Err(text) = result {
                out.error(source, text);
            }
        })
    }

    fn reply<'a>(
        &'a mut self,
        reply: Reply,
        answer: MockReply,
        out: &'a mut Outlet,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            // A command that named no reply topic (and no `replies` topic is set) gets no answer.
            if let Reply::Mqtt(Some(route)) = reply {
                self.publish_reply(answer, route, out).await;
            }
        })
    }

    fn turn_away(&mut self, reply: Reply, _answer: MockReply) -> Option<Reply> {
        // MQTT has no way to refuse a command: nothing is published.
        Some(reply)
    }

    fn connected<'a>(&'a mut self, node: &'a str, up: bool) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(client) = self.clients.get_mut(node) {
                if up {
                    client.reconnect().await;
                } else {
                    client.drop_connection().await;
                }
            }
        })
    }

    fn finish(&mut self) -> BoxFuture<'_, Vec<String>> {
        let clients = std::mem::take(&mut self.clients);
        Box::pin(async move {
            let mut problems = Vec::new();
            for (_, client) in clients {
                problems.extend(client.stop().await);
            }
            problems
        })
    }

    fn close(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// A publish that waits at most 5 s for room in the client's queue.
async fn in_time(
    publish: impl std::future::Future<Output = Result<(), String>>,
) -> Result<(), String> {
    tokio::time::timeout(Duration::from_secs(5), publish)
        .await
        .unwrap_or_else(|_| Err("the MQTT client's queue stayed full for 5 s".into()))
}
