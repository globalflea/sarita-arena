// Copyright (c) 2026 the Sarita project authors

//! JSON Schema validation with Ajv 8 in QuickJS (Swift `SchemaValidator`): the bundle Swift ships
//! (`resources/ajv-bundle.js`), dialect 2020-12 (OpenAPI 3.1) or draft-07 (OpenAPI 3.0 with `nullable`, Swagger 2.0,
//! AsyncAPI). Schemas and values cross as JSON text; compiled schemas are kept by their text, up to a bound.

use std::collections::BTreeMap;
use std::fmt;

use rquickjs::context::EvalOptions;
use rquickjs::{Coerced, Function};

use crate::engine::{Engine, error_text};
use crate::error::ValidatorError;

const AJV_BUNDLE: &str = include_str!("../resources/ajv-bundle.js");

/// The engine's heap (Swift's: 128 MiB).
const MEMORY_BYTES: usize = 128 << 20;
/// The JavaScript stack: compiling a deeply nested schema recurses. 1 MiB fits the 2 MiB of an ordinary spawned
/// thread (and the 8 MiB of a main thread) with room for the caller; a schema that needs more is an error.
const STACK_BYTES: usize = 1 << 20;
/// Interrupt checks for loading Ajv and for each validation (about 10 000 instructions each).
const BUDGET: u64 = 50_000;
/// Compiled schemas kept before the engine is started afresh (Swift's cache grew without bound).
const MAX_CACHED: usize = 256;

/// A JSON Schema dialect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dialect {
    /// 2020-12 (OpenAPI 3.1).
    Draft2020,
    /// draft-07 (OpenAPI 3.0, Swagger 2.0, AsyncAPI).
    Draft07,
}

impl Dialect {
    /// The name Ajv's bundle knows it by.
    pub const fn as_str(self) -> &'static str {
        match self {
            Dialect::Draft2020 => "2020-12",
            Dialect::Draft07 => "draft-07",
        }
    }
}

/// A place where a value breaks its schema: `/items/0/bay must be integer`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SchemaViolation {
    /// JSON Pointer into the value (`""` is the value itself).
    pub path: String,
    /// The JSON Schema keyword that failed (`type`, `required`, `enum`, …).
    pub keyword: String,
    /// Ajv's message.
    pub message: String,
}

impl fmt::Display for SchemaViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = if self.path.is_empty() {
            "(body)"
        } else {
            &self.path
        };
        write!(f, "{path} {}", self.message)
    }
}

/// Ajv in its own QuickJS engine, started on first use.
#[derive(Default)]
pub struct SchemaValidator {
    engine: Option<Engine>,
    /// Documents registered with [`add_document`](SchemaValidator::add_document), registered again after a restart.
    documents: Vec<(String, Dialect, String)>,
    /// Schema text → its key in Ajv's cache of compiled schemas.
    keys: BTreeMap<String, String>,
}

impl fmt::Debug for SchemaValidator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SchemaValidator")
            .field("started", &self.engine.is_some())
            .field("documents", &self.documents.len())
            .field("cached", &self.keys.len())
            .finish()
    }
}

impl SchemaValidator {
    /// A validator; Ajv is loaded on first use.
    pub fn new() -> SchemaValidator {
        SchemaValidator::default()
    }

    /// Makes `document`'s `#/…` references resolvable as `id#/…` (a whole OpenAPI or AsyncAPI document).
    ///
    /// # Errors
    /// Ajv cannot be loaded or rejects the document.
    pub fn add_document(
        &mut self,
        document_json: &str,
        id: &str,
        dialect: Dialect,
    ) -> Result<(), ValidatorError> {
        if self
            .documents
            .iter()
            .any(|(known, d, _)| known == id && *d == dialect)
        {
            return Ok(());
        }
        self.documents
            .push((id.to_owned(), dialect, document_json.to_owned()));
        if self.engine.is_some() {
            self.invoke("arenaAddDocument", &[id, dialect.as_str(), document_json])?;
        }
        Ok(())
    }

    /// The violations of `value_json` against `schema_json` (empty: valid).
    ///
    /// # Errors
    /// The schema cannot be compiled, or the engine fails (a limit reached).
    pub fn validate(
        &mut self,
        value_json: &str,
        schema_json: &str,
        dialect: Dialect,
    ) -> Result<Vec<SchemaViolation>, ValidatorError> {
        if !self.keys.contains_key(schema_json) && self.keys.len() >= MAX_CACHED {
            // Start afresh: the old engine and every schema it compiled are freed.
            self.engine = None;
            self.keys.clear();
        }
        let next = format!("s{}", self.keys.len());
        let key = self
            .keys
            .entry(schema_json.to_owned())
            .or_insert(next)
            .clone();
        let output = self.invoke(
            "arenaValidate",
            &[&key, dialect.as_str(), schema_json, value_json],
        )?;
        let json: serde_json::Value = serde_json::from_str(&output)
            .map_err(|_| ValidatorError::UnusableSchema(output.clone()))?;
        let Some(items) = json.as_array() else {
            let why = match json.get("error") {
                Some(serde_json::Value::String(text)) => text.clone(),
                Some(other) => other.to_string(),
                None => output,
            };
            return Err(ValidatorError::UnusableSchema(why));
        };
        let text = |item: &serde_json::Value, key: &str| {
            item.get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        Ok(items
            .iter()
            .filter(|item| item.is_object())
            .map(|item| SchemaViolation {
                path: text(item, "path"),
                keyword: text(item, "keyword"),
                message: text(item, "message"),
            })
            .collect())
    }

    /// Calls a global function of the bundle with string arguments, loading Ajv (and the documents) first.
    fn invoke(&mut self, function: &str, arguments: &[&str]) -> Result<String, ValidatorError> {
        if self.engine.is_none() {
            let engine = load()?;
            for (id, dialect, document) in &self.documents {
                call(
                    &engine,
                    "arenaAddDocument",
                    &[id, dialect.as_str(), document],
                )?;
            }
            self.engine = Some(engine);
        }
        let Some(engine) = &self.engine else {
            return Err(ValidatorError::Engine("JavaScript: no runtime".to_owned()));
        };
        call(engine, function, arguments)
    }
}

fn load() -> Result<Engine, ValidatorError> {
    let engine = Engine::new(MEMORY_BYTES, STACK_BYTES)
        .map_err(|why| ValidatorError::Engine(format!("JavaScript: {why}")))?;
    engine
        .enter(BUDGET, |ctx| {
            let mut options = EvalOptions::default();
            options.global = true;
            options.strict = false;
            options.filename = Some("ajv-bundle.js".to_owned());
            ctx.eval_with_options::<(), _>(AJV_BUNDLE, options)
                .map_err(|e| error_text(&ctx, &e))
        })
        .map_err(|why| ValidatorError::Engine(format!("loading Ajv: JavaScript: {why}")))?;
    Ok(engine)
}

fn call(engine: &Engine, function: &str, arguments: &[&str]) -> Result<String, ValidatorError> {
    engine
        .enter(BUDGET, |ctx| {
            let run = || -> rquickjs::Result<String> {
                let target: Function = ctx.globals().get(function)?;
                let arguments: Vec<rquickjs::String> = arguments
                    .iter()
                    .map(|a| rquickjs::String::from_str(ctx.clone(), a))
                    .collect::<rquickjs::Result<_>>()?;
                let mut args = rquickjs::function::Args::new(ctx.clone(), arguments.len());
                for argument in arguments {
                    args.push_arg(argument)?;
                }
                let Coerced(text) = target.call_arg::<Coerced<String>>(args)?;
                Ok(text)
            };
            run().map_err(|e| error_text(&ctx, &e))
        })
        .map_err(|why| ValidatorError::Engine(format!("JavaScript: {why}")))
}
