// Copyright (c) 2026 the Sarita project authors

//! Synchronous LSP 3.17 request/notification dispatcher for `sarita-arena-lsp`.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};

use serde_json::{Value, json};

use crate::diagnostics::check_document;
use crate::format::{FormatOptions, format_document};
use crate::navigation::{completions, find_definition, hover_markdown};
use crate::protocol::{LspPosition, error_response, notification, ok_response, uri_to_path};
use crate::symbols::document_symbols;
use crate::transport::{TransportError, read_message, write_message};

const ERR_INVALID_PARAMS: i32 = -32602;
const ERR_METHOD_NOT_FOUND: i32 = -32601;
const ERR_REQUEST_FAILED: i32 = -32803;

/// Outcome of handling one incoming JSON-RPC message.
#[derive(Debug, Default)]
pub struct DispatchOutcome {
    /// Outbound JSON-RPC responses and notifications to send in order.
    pub outbound: Vec<Value>,
    /// Whether the client sent `exit` and the server loop should terminate.
    pub should_exit: bool,
}

/// Single-owner Language Server state holding open document buffers and formatting settings.
#[derive(Debug, Default)]
pub struct Server {
    documents: BTreeMap<String, String>,
    strip_comments: bool,
    shutdown_requested: bool,
}

impl Server {
    /// Creates a new LSP server instance with default settings.
    pub fn new() -> Server {
        Server::default()
    }

    /// Runs the blocking LSP loop reading from `reader` and writing responses/notifications to `writer`.
    pub fn run_stdio(
        &mut self,
        reader: &mut impl BufRead,
        writer: &mut impl Write,
    ) -> Result<u8, TransportError> {
        while let Some(message) = read_message(reader)? {
            let outcome = self.handle_message(message);
            for out in &outcome.outbound {
                write_message(writer, out)?;
            }
            if outcome.should_exit {
                return Ok(if self.shutdown_requested { 0 } else { 1 });
            }
        }
        Ok(0)
    }

    /// Processes a single incoming JSON-RPC request or notification.
    pub fn handle_message(&mut self, message: Value) -> DispatchOutcome {
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match message.get("id").cloned() {
            Some(id) => DispatchOutcome {
                outbound: vec![self.handle_request(id, &method, &params)],
                should_exit: false,
            },
            None => self.handle_notification(&method, &params),
        }
    }

    fn handle_request(&mut self, id: Value, method: &str, params: &Value) -> Value {
        match method {
            "initialize" => {
                self.apply_settings(params.get("initializationOptions"));
                ok_response(
                    id,
                    json!({
                        "capabilities": {
                            "textDocumentSync": {
                                "openClose": true,
                                "change": 1,
                                "save": { "includeText": true }
                            },
                            "documentFormattingProvider": true,
                            "documentSymbolProvider": true,
                            "definitionProvider": true,
                            "hoverProvider": true,
                            "completionProvider": { "triggerCharacters": [".", "\"", ":"] }
                        },
                        "serverInfo": {
                            "name": "sarita-arena-lsp",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    }),
                )
            }
            "shutdown" => {
                self.shutdown_requested = true;
                ok_response(id, Value::Null)
            }
            "textDocument/formatting" | "saritaArena/format" => {
                self.request_formatting(id, method, params)
            }
            "textDocument/documentSymbol" => {
                let Some((uri, text)) = self.doc_from_params(params) else {
                    return ok_response(id, json!([]));
                };
                let syms = document_symbols(&uri, &text);
                ok_response(id, serde_json::to_value(syms).unwrap_or_else(|_| json!([])))
            }
            "textDocument/definition" => {
                let Some((uri, text, pos)) = self.doc_position_from_params(params) else {
                    return ok_response(id, Value::Null);
                };
                let loc = find_definition(&uri, &text, pos);
                ok_response(id, serde_json::to_value(loc).unwrap_or(Value::Null))
            }
            "textDocument/hover" => {
                let Some((uri, text, pos)) = self.doc_position_from_params(params) else {
                    return ok_response(id, Value::Null);
                };
                match hover_markdown(&uri, &text, pos) {
                    Some(md) => ok_response(
                        id,
                        json!({ "contents": { "kind": "markdown", "value": md } }),
                    ),
                    None => ok_response(id, Value::Null),
                }
            }
            "textDocument/completion" => {
                let Some((uri, text, pos)) = self.doc_position_from_params(params) else {
                    return ok_response(id, json!([]));
                };
                let list = completions(&uri, &text, pos);
                ok_response(id, serde_json::to_value(list).unwrap_or_else(|_| json!([])))
            }
            _ => error_response(
                id,
                ERR_METHOD_NOT_FOUND,
                format!("unknown method '{method}'"),
            ),
        }
    }

    fn handle_notification(&mut self, method: &str, params: &Value) -> DispatchOutcome {
        match method {
            "exit" => DispatchOutcome {
                outbound: Vec::new(),
                should_exit: true,
            },
            "workspace/didChangeConfiguration" => {
                self.apply_settings(params.get("settings"));
                DispatchOutcome::default()
            }
            "textDocument/didOpen" => {
                if let (Some(uri), Some(text)) = (
                    params.pointer("/textDocument/uri").and_then(Value::as_str),
                    params.pointer("/textDocument/text").and_then(Value::as_str),
                ) {
                    self.documents.insert(uri.to_owned(), text.to_owned());
                    return self.publish_diagnostics_for(uri, text);
                }
                DispatchOutcome::default()
            }
            "textDocument/didChange" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str)
                    && let Some(text) = params
                        .get("contentChanges")
                        .and_then(Value::as_array)
                        .and_then(|c| c.last())
                        .and_then(|item| item.get("text"))
                        .and_then(Value::as_str)
                {
                    self.documents.insert(uri.to_owned(), text.to_owned());
                    return self.publish_diagnostics_for(uri, text);
                }
                DispatchOutcome::default()
            }
            "textDocument/didSave" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) {
                    if let Some(text) = params.get("text").and_then(Value::as_str) {
                        self.documents.insert(uri.to_owned(), text.to_owned());
                    }
                    if let Some(text) = self.load_or_cached(uri) {
                        return self.publish_diagnostics_for(uri, &text);
                    }
                }
                DispatchOutcome::default()
            }
            "textDocument/didClose" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) {
                    self.documents.remove(uri);
                    return DispatchOutcome {
                        outbound: vec![notification(
                            "textDocument/publishDiagnostics",
                            json!({ "uri": uri, "diagnostics": [] }),
                        )],
                        should_exit: false,
                    };
                }
                DispatchOutcome::default()
            }
            _ => DispatchOutcome::default(),
        }
    }

    fn request_formatting(&self, id: Value, method: &str, params: &Value) -> Value {
        let Some((uri, text)) = self.doc_from_params(params) else {
            return error_response(id, ERR_INVALID_PARAMS, "missing textDocument.uri");
        };
        let force_strip = method == "saritaArena/format"
            && params
                .get("stripComments")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let option_strip = params
            .pointer("/options/stripComments")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let display_name = uri_to_path(&uri)
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| uri.clone());
        let opts = FormatOptions {
            strip_comments: self.strip_comments || force_strip || option_strip,
        };
        match format_document(&uri, &display_name, &text, opts) {
            Ok(edits) => ok_response(
                id,
                serde_json::to_value(edits).unwrap_or_else(|_| json!([])),
            ),
            Err(err) => error_response(id, ERR_REQUEST_FAILED, err.to_string()),
        }
    }

    fn publish_diagnostics_for(&self, uri: &str, text: &str) -> DispatchOutcome {
        let diagnostics = check_document(uri, text);
        DispatchOutcome {
            outbound: vec![notification(
                "textDocument/publishDiagnostics",
                json!({ "uri": uri, "diagnostics": diagnostics }),
            )],
            should_exit: false,
        }
    }

    fn apply_settings(&mut self, root: Option<&Value>) {
        if let Some(strip) = root
            .and_then(|r| {
                r.pointer("/saritaArena/format/stripComments")
                    .or_else(|| r.pointer("/format/stripComments"))
                    .or_else(|| r.get("stripComments"))
            })
            .and_then(Value::as_bool)
        {
            self.strip_comments = strip;
        }
    }

    fn doc_from_params(&self, params: &Value) -> Option<(String, String)> {
        let uri = params
            .pointer("/textDocument/uri")
            .or_else(|| params.get("uri"))
            .and_then(Value::as_str)?;
        let text = self.load_or_cached(uri)?;
        Some((uri.to_owned(), text))
    }

    fn doc_position_from_params(&self, params: &Value) -> Option<(String, String, LspPosition)> {
        let (uri, text) = self.doc_from_params(params)?;
        let line = u32::try_from(params.pointer("/position/line")?.as_u64()?).ok()?;
        let character = u32::try_from(params.pointer("/position/character")?.as_u64()?).ok()?;
        Some((uri, text, LspPosition { line, character }))
    }

    fn load_or_cached(&self, uri: &str) -> Option<String> {
        if let Some(cached) = self.documents.get(uri) {
            return Some(cached.clone());
        }
        std::fs::read_to_string(uri_to_path(uri)?).ok()
    }
}
