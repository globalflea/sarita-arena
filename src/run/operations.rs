// Copyright (c) 2026 the Sarita project authors

//! Operation coverage of mocks with a contract (Swift `CoverageReport.countOperation`, guide 17.6).

use super::Message;
use super::engine::Engine;
use crate::contract::{MessageAction, address_matches};

impl Engine<'_, '_> {
    /// Operation coverage (Swift `CoverageReport.countOperation`): a request delivered to a mock with a contract
    /// counts its operation (or, AsyncAPI, the message received on its topic); a message a mock with a contract
    /// sends counts as `send TYPE` when the contract describes it.
    pub(super) fn count_operations(&mut self, message: &Message) {
        let mocks = &self.plan.mocks;
        let contract_of = |node: &str| {
            mocks
                .template_of(node)
                .and_then(|t| mocks.templates.get(t).map(|template| (t, template)))
                .and_then(|(t, template)| template.contract.as_ref().map(|c| (t.to_owned(), c)))
        };
        if let Some(request) = &message.request
            && let Some((template, contract)) = contract_of(&message.target)
        {
            if let Some(operation) = contract.operation(&message.event_type, &request.path) {
                let key = format!("{} {}", operation.method, operation.path);
                self.st.coverage.operation(&template, &key);
            } else if let Some(topic) = request.headers.get("mqtt-topic")
                && let Some(found) = contract.messages.iter().find(|m| {
                    m.action == MessageAction::Receive && address_matches(&m.address, topic)
                })
            {
                self.st
                    .coverage
                    .operation(&template, &format!("receive {}", found.name));
            }
        }
        if let Some((template, contract)) = contract_of(&message.source)
            && contract
                .messages
                .iter()
                .any(|m| m.action == MessageAction::Send && m.name == message.event_type)
        {
            self.st
                .coverage
                .operation(&template, &format!("send {}", message.event_type));
        }
    }
}
