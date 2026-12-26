// Copyright (c) 2026 the Sarita project authors

//! Body checks against a contract's schemas with Ajv (Swift `ContractValidation`).

use sarita_arena_js::{Dialect, SchemaValidator, ValidatorError};

use super::model::{ApiContract, ContractFormat};
use crate::value::{Object, Value};

/// 2020-12 for OpenAPI 3.1 (drafts are 3.1); draft-07 for OpenAPI 3.0 (`nullable`), Swagger 2.0 and AsyncAPI.
pub fn dialect(contract: &ApiContract) -> Dialect {
    if contract.format == ContractFormat::OpenApi && contract.version.starts_with("3.1") {
        Dialect::Draft2020
    } else {
        Dialect::Draft07
    }
}

/// Registers `contract`'s document with `validator`, so the references the reader left in place
/// (self-references) resolve; returns the id they are rebased to (`urn:arena:contract:<FNV-1a of the JSON>`).
///
/// # Errors
/// Ajv cannot be loaded or rejects the document.
pub fn prepare(
    contract: &ApiContract,
    validator: &mut SchemaValidator,
) -> Result<Option<String>, ValidatorError> {
    let Some(document) = &contract.document else {
        return Ok(None);
    };
    let text = document.canonical_json();
    let id = format!("urn:arena:contract:{:x}", fnv1a(&text));
    validator.add_document(&text, &id, dialect(contract))?;
    Ok(Some(id))
}

/// `#/components/…` → `id#/components/…` everywhere in `schema`.
pub fn rebase(schema: &Value, id: Option<&str>) -> Value {
    let Some(id) = id else {
        return schema.clone();
    };
    match schema {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| match value {
                    Value::String(reference) if key == "$ref" && reference.starts_with('#') => {
                        (key.clone(), Value::String(format!("{id}{reference}")))
                    }
                    _ => (key.clone(), rebase(value, Some(id))),
                })
                .collect::<Object>(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| rebase(v, Some(id))).collect()),
        other => other.clone(),
    }
}

/// The violations of `value` against `schema`, one line each, prefixed by `label`.
///
/// # Errors
/// The schema cannot be used, or the validator fails.
pub fn check(
    value: &Value,
    schema: &Value,
    label: &str,
    contract: &ApiContract,
    document_id: Option<&str>,
    validator: &mut SchemaValidator,
) -> Result<Vec<String>, ValidatorError> {
    let schema = rebase(schema, document_id).canonical_json();
    let found = validator.validate(&value.canonical_json(), &schema, dialect(contract))?;
    Ok(found.iter().map(|v| format!("{label}: {v}")).collect())
}

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
