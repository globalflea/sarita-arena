// Copyright (c) 2026 the Sarita project authors

//! Observed traffic against a contract (Swift `ContractReport`): requests and statuses the contract does not
//! describe, operations no request exercised, and bodies that break their schemas.

use std::collections::BTreeMap;

use sarita_arena_js::{SchemaValidator, ValidatorError};

use super::draft::ObservedExchange;
use super::model::ApiContract;
use super::validation::{check, prepare};
use crate::value::Value;

/// What `contract check` found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContractReport {
    /// `METHOD path` of requests no operation describes.
    pub undocumented: Vec<String>,
    /// `METHOD path → status` of answers with a status the operation does not document.
    pub undocumented_statuses: Vec<String>,
    /// Requests without a response.
    pub unanswered: Vec<String>,
    /// Operation → how many requests exercised it.
    pub exercised: BTreeMap<String, u64>,
    /// Operations no request exercised, in contract order.
    pub unexercised: Vec<String>,
    /// `POST /x request: /bay must be integer`, `… response 202: (body) must have required property 'job'`.
    pub invalid_bodies: Vec<String>,
}

impl ContractReport {
    /// Whether the traffic conforms: nothing undocumented and no invalid body.
    pub fn conforms(&self) -> bool {
        self.undocumented.is_empty()
            && self.undocumented_statuses.is_empty()
            && self.invalid_bodies.is_empty()
    }

    /// Paths, methods and statuses of `exchanges` against `contract`.
    pub fn check(contract: &ApiContract, exchanges: &[ObservedExchange]) -> ContractReport {
        let mut report = ContractReport::default();
        for exchange in exchanges {
            let call = format!("{} {}", exchange.method, exchange.path);
            let Some(operation) = contract.operation(&exchange.method, &exchange.path) else {
                report.undocumented.push(call);
                continue;
            };
            let name = format!("{} {}", operation.method, operation.path);
            let count = report.exercised.entry(name).or_insert(0);
            *count = count.saturating_add(1);
            let Some(status) = exchange.status else {
                report.unanswered.push(call);
                continue;
            };
            if operation.response_for(status).is_none() {
                report
                    .undocumented_statuses
                    .push(format!("{call} → {status}"));
            }
        }
        report.unexercised = contract
            .operations
            .iter()
            .map(|op| format!("{} {}", op.method, op.path))
            .filter(|name| !report.exercised.contains_key(name))
            .collect();
        report
    }

    /// Adds `invalid_bodies`: each request body against its operation's request schema, each response body
    /// against the schema of the status that covers it. Bodies without a schema are not checked.
    ///
    /// # Errors
    /// The validator fails or a schema cannot be used.
    pub fn validate_bodies(
        &mut self,
        contract: &ApiContract,
        exchanges: &[ObservedExchange],
        validator: &mut SchemaValidator,
    ) -> Result<(), ValidatorError> {
        let id = prepare(contract, validator)?;
        for exchange in exchanges {
            let Some(operation) = contract.operation(&exchange.method, &exchange.path) else {
                continue;
            };
            let call = format!("{} {}", exchange.method, exchange.path);
            if let Some(schema) = &operation.request
                && exchange.body != Value::Null
            {
                let label = format!("{call} request");
                self.invalid_bodies.extend(check(
                    &exchange.body,
                    schema,
                    &label,
                    contract,
                    id.as_deref(),
                    validator,
                )?);
            }
            if let Some(status) = exchange.status
                && let Some(key) = operation.response_for(status)
                && let Some(schema) = operation.responses.get(&key)
                && *schema != Value::Null
                && let Some(body) = &exchange.response_body
            {
                let label = format!("{call} response {status}");
                self.invalid_bodies.extend(check(
                    body,
                    schema,
                    &label,
                    contract,
                    id.as_deref(),
                    validator,
                )?);
            }
        }
        Ok(())
    }
}
