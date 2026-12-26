// Copyright (c) 2026 the Sarita project authors

//! The protocols compiled into the runner, each behind its Cargo feature, as the registry describes them. Their code is
//! in `crate::transport`; what a run asks of them besides carrying messages is in `http.rs` and `mqtt.rs`.

use sarita_arena::lang::ast::ComponentKind::{self, Mock, Proxy, Uut};

use super::http::Http;
use super::mqtt::Mqtt;
use super::{Capabilities, Provides};

/// A protocol that is part of the runner when its Cargo feature is on.
#[derive(Debug, Clone, Copy)]
pub struct BuiltIn {
    /// The pack's name, as `protocol:` writes it.
    pub name: &'static str,
    /// The protocol's name in messages.
    pub label: &'static str,
    /// The Cargo feature that brings it.
    pub feature: &'static str,
    /// Whether this build has it.
    pub built: bool,
    /// The kinds of component it carries, each with the property that binds one to it.
    pub binds: &'static [(ComponentKind, &'static str)],
    /// Its request and answer, in words.
    request_and_answer: &'static str,
    /// What a run asks of it.
    pub capabilities: &'static dyn Capabilities,
}

impl BuiltIn {
    /// The property that binds a component of this kind to the protocol; `None` when it carries no such component.
    pub fn property(&self, kind: ComponentKind) -> Option<&'static str> {
        let found = self.binds.iter().find(|(k, _)| *k == kind);
        found.map(|(_, property)| *property)
    }

    pub(super) fn provides(&self) -> Provides {
        Provides::new(Some(self.request_and_answer.to_owned()), self.capabilities)
    }
}

/// HTTP.
pub const HTTP: BuiltIn = BuiltIn {
    name: "http",
    label: "HTTP",
    feature: "http",
    built: cfg!(feature = "http"),
    binds: &[(Mock, "listen"), (Proxy, "listen"), (Uut, "url")],
    request_and_answer: "a method, a path and a body, answered with a status",
    capabilities: &Http,
};

/// MQTT.
pub const MQTT: BuiltIn = BuiltIn {
    name: "mqtt",
    label: "MQTT",
    feature: "mqtt",
    built: cfg!(feature = "mqtt"),
    binds: &[(Mock, "url")],
    request_and_answer: "a message on the `commands` topic, answered on its response topic or on `replies`",
    capabilities: &Mqtt,
};

/// Every protocol the runner can be built with, whether or not this build has it.
pub const BUILT_IN: [&BuiltIn; 2] = [&HTTP, &MQTT];
