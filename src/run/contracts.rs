// Copyright (c) 2026 the Sarita project authors

//! Contracts on mocks during a run (Swift `ArenaScriptRunner+Contracts`, guide 15.4): every request delivered to
//! a mock with `[contract: …]`, every response it gives and (AsyncAPI) every message it sends is checked: the
//! operation must be in the contract, its status documented, its body valid. A mismatch is a `contract` failure
//! with a `CONTRACT_VIOLATION` frame, at the mock's declaration.
//!
//! The run owns one schema validator (one QuickJS engine) for all its contracts, used synchronously.

use std::collections::BTreeMap;

use sarita_arena_js::SchemaValidator;

use super::engine::Engine;
use super::{Message, Request};
use crate::contract::{
    ApiContract, ContractFormat, MessageAction, address_matches, check, prepare,
};
use crate::lang::SourcePath;
use crate::report::{Failure, FailureKind};
use crate::value::Value;

/// The contracts of a run's mock instances and the run's validator.
#[derive(Debug)]
pub(super) struct ContractChecks<'p> {
    validator: SchemaValidator,
    by_node: BTreeMap<String, Entry<'p>>,
}

#[derive(Debug)]
struct Entry<'p> {
    contract: &'p ApiContract,
    document_id: Option<String>,
    /// The mock template whose declaration locates a violation (`None` for a real node).
    template: Option<String>,
}

impl Engine<'_, '_> {
    /// Before the mocks start: registers each contract's document (a contract that cannot be used is a violation
    /// at time 0). Mocks with `[contract: …]` and real nodes given one (`Runner::with_contract`) are prepared
    /// together, in node-name order; a real node's contract replaces a mock's.
    pub(super) fn prepare_contracts(&mut self) {
        let plan = self.plan;
        let mut contracts: BTreeMap<String, (&ApiContract, Option<String>)> = BTreeMap::new();
        for instance in plan.mocks.instances.values() {
            if let Some(contract) = plan
                .mocks
                .templates
                .get(&instance.template)
                .and_then(|t| t.contract.as_ref())
            {
                let template = Some(instance.template.clone());
                contracts.insert(instance.name.clone(), (contract, template));
            }
        }
        for (node, contract) in &self.ext.contracts {
            contracts.insert(node.clone(), (*contract, None));
        }
        if contracts.is_empty() {
            return;
        }
        let mut validator = SchemaValidator::new();
        let mut by_node = BTreeMap::new();
        let mut problems = Vec::new();
        for (node, (contract, template)) in contracts {
            let document_id = match prepare(contract, &mut validator) {
                Ok(id) => id,
                Err(error) => {
                    let message =
                        format!("its contract {} cannot be used: {error}", contract.title);
                    problems.push((node.clone(), template.clone(), message));
                    None
                }
            };
            let entry = Entry {
                contract,
                document_id,
                template,
            };
            by_node.insert(node, entry);
        }
        self.st.contracts = Some(ContractChecks { validator, by_node });
        for (node, template, message) in problems {
            self.violation(&node, template.as_deref(), &message, None);
        }
    }

    /// Checks a delivered message (its `DELIVERED` frame is `frame`).
    pub(super) fn check_contracts(&mut self, message: &Message, frame: u64) {
        let Some(checks) = self.st.contracts.as_mut() else {
            return;
        };
        let mut found: Vec<(String, Option<String>, String)> = Vec::new();
        if let Some(request) = &message.request
            && let Some(entry) = checks.by_node.get(&message.target)
        {
            for problem in request_problems(request, &message.payload, entry, &mut checks.validator)
            {
                found.push((message.target.clone(), entry.template.clone(), problem));
            }
        }
        if message.request.is_none()
            && let Some(entry) = checks.by_node.get(&message.source)
        {
            let problems = if message.event_type == "RESPONSE" {
                response_problems(&message.payload, entry, &mut checks.validator)
            } else {
                send_problems(
                    &message.event_type,
                    &message.payload,
                    entry,
                    &mut checks.validator,
                )
            };
            for problem in problems {
                found.push((message.source.clone(), entry.template.clone(), problem));
            }
        }
        for (node, template, problem) in found {
            self.violation(&node, template.as_deref(), &problem, Some(frame));
        }
    }

    fn violation(
        &mut self,
        node: &str,
        template: Option<&str>,
        message: &str,
        delivered: Option<u64>,
    ) {
        let text = format!("{node}: {message}");
        let recorded = self.st.record(node, "CONTRACT_VIOLATION", text.clone());
        let location = template.and_then(|t| self.location(&SourcePath::Mock(t.to_owned())));
        let failure = Failure {
            location,
            rule: Some(format!("contract {node}")),
            scene: Some(self.st.active_scene.clone()),
            frames: delivered.into_iter().chain([recorded]).collect(),
            ..Failure::new(FailureKind::Contract, text, self.st.now, self.options.seed)
        };
        self.st.failures.push(failure);
    }
}

fn request_problems(
    request: &Request,
    body: &Value,
    entry: &Entry<'_>,
    validator: &mut SchemaValidator,
) -> Vec<String> {
    let contract = entry.contract;
    if contract.format == ContractFormat::AsyncApi {
        let topic = request.headers.get("mqtt-topic").unwrap_or(&request.path);
        let Some(operation) = contract
            .messages
            .iter()
            .find(|m| m.action == MessageAction::Receive && address_matches(&m.address, topic))
        else {
            return vec![format!(
                "message on {topic} is not in its contract ({})",
                contract.title
            )];
        };
        return body_problems(
            body,
            operation.payload.as_ref(),
            &format!("message on {topic}"),
            entry,
            validator,
        );
    }
    let call = format!("{} {}", request.method, request.path);
    let Some(operation) = contract.operation(&request.method, &request.path) else {
        return vec![format!(
            "{call} is not in its contract ({})",
            contract.title
        )];
    };
    if *body == Value::Null {
        return Vec::new();
    }
    body_problems(
        body,
        operation.request.as_ref(),
        &format!("{call} request"),
        entry,
        validator,
    )
}

fn response_problems(
    payload: &Value,
    entry: &Entry<'_>,
    validator: &mut SchemaValidator,
) -> Vec<String> {
    let contract = entry.contract;
    let (ContractFormat::OpenApi, Value::Object(response)) = (contract.format, payload) else {
        return Vec::new();
    };
    let (Some(method), Some(path)) = (
        response.get("method").and_then(Value::as_str),
        response.get("path").and_then(Value::as_str),
    ) else {
        return Vec::new();
    };
    let Some(operation) = contract.operation(method, path) else {
        return Vec::new();
    };
    let status = response
        .get("status")
        .and_then(Value::as_integer)
        .unwrap_or(0);
    let call = format!("{method} {path}");
    let Some(key) = operation.response_for(status) else {
        return vec![format!(
            "{call} answered {status}, a status its contract does not document"
        )];
    };
    match response.get("body") {
        Some(body) if *body != Value::Null => body_problems(
            body,
            operation.responses.get(&key),
            &format!("{call} response {status}"),
            entry,
            validator,
        ),
        _ => Vec::new(),
    }
}

fn send_problems(
    event_type: &str,
    payload: &Value,
    entry: &Entry<'_>,
    validator: &mut SchemaValidator,
) -> Vec<String> {
    let contract = entry.contract;
    if contract.format != ContractFormat::AsyncApi {
        return Vec::new();
    }
    let Some(operation) = contract
        .messages
        .iter()
        .find(|m| m.action == MessageAction::Send && m.name == event_type)
    else {
        return vec![format!(
            "sends {event_type}, a message its contract ({}) does not describe",
            contract.title
        )];
    };
    body_problems(
        payload,
        operation.payload.as_ref(),
        &format!("{event_type} message"),
        entry,
        validator,
    )
}

fn body_problems(
    body: &Value,
    schema: Option<&Value>,
    label: &str,
    entry: &Entry<'_>,
    validator: &mut SchemaValidator,
) -> Vec<String> {
    let Some(schema) = schema.filter(|s| **s != Value::Null) else {
        return Vec::new();
    };
    match check(
        body,
        schema,
        label,
        entry.contract,
        entry.document_id.as_deref(),
        validator,
    ) {
        Ok(lines) => lines,
        Err(error) => vec![format!("{label}: {error}")],
    }
}
