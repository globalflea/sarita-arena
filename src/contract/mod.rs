// Copyright (c) 2026 the Sarita project authors

//! API contracts (guide chapter 15): OpenAPI 2.0/3.x and AsyncAPI 2.x/3.x documents in JSON or YAML, their
//! operations and messages with `$ref`s resolved, body checks with Ajv ([`sarita_arena_js::SchemaValidator`]),
//! contracts on mocks (`run/contracts.rs`), and `contract show|draft|check` (traffic from a trace, a draft
//! inferred from it, a draft merged into a document). [`Catalogue`]: the messages of an OpenAPI document or of a
//! described protocol, with the fields a form needs.

mod catalogue;
mod draft;
mod error;
mod frames;
mod inference;
mod model;
mod ordered;
mod readers;
mod refs;
mod report;
mod spec;
mod validation;
mod writer;
mod yaml;
mod yaml_analysis;
mod yaml_emit;
mod yaml_scalar;

pub use catalogue::{
    Alternative, Answer, Catalogue, CatalogueError, Choice, Entry, Field, FileReader,
    MAX_ANSWER_BYTES, MAX_CATALOGUE_BYTES, MAX_CATALOGUE_FILES, MAX_DESCRIPTION, MAX_ENTRIES,
    MAX_ENTRY_BYTES, MAX_FIELD_DEPTH, MAX_PROBLEMS, MAX_VALUE_BYTES, Place, Problem,
};
pub use draft::{ObservedExchange, draft, template};
pub use error::ContractError;
pub use frames::read_frames;
pub use inference::schema as infer_schema;
pub use model::{
    ApiContract, ContractFormat, HttpOperation, MessageAction, MessageOperation, address_matches,
};
pub use readers::METHODS;
pub use refs::MAX_EXPANDED_VALUES;
pub use report::ContractReport;
/// The JSON Schema validator contracts check bodies with (QuickJS and Ajv).
pub use sarita_arena_js::{Dialect, SchemaValidator, ValidatorError};
/// A checked description of a message format, whose messages a [`Catalogue`] can list.
pub use sarita_arena_wire::Protocol;
pub use spec::{MAX_SPEC_BYTES, load_spec, parse_spec, spec_json, spec_yaml, to_json};
pub use validation::{check, dialect, prepare, rebase};
pub use writer::{KEY_ORDER, document as openapi_document, merge as merge_draft};
pub use yaml::{MAX_YAML_DEPTH, MAX_YAML_VALUES, YamlError, parse_yaml};
