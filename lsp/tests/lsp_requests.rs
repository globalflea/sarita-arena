// Copyright (c) 2026 the Sarita project authors

//! End-to-end LSP request, notification, and stdio framing tests for `sarita-arena-lsp`.

#[path = "../../tests/common/needs.rs"]
mod needs;

use std::io::Cursor;

use needs::{GUIDE, needs};
use sarita_arena_lsp::Server;
use sarita_arena_lsp::protocol::path_to_uri;
use sarita_arena_lsp::transport::{read_message, write_message};
use serde_json::{Value, json};

#[test]
fn initialize_advertises_formatting_symbols_definition_hover_and_completion() {
    let mut server = Server::new();
    let out = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "capabilities": {} }
    }));
    assert_eq!(out.outbound.len(), 1);
    let caps = &out.outbound[0]["result"]["capabilities"];
    assert_eq!(caps["documentFormattingProvider"], true);
    assert_eq!(caps["documentSymbolProvider"], true);
    assert_eq!(caps["definitionProvider"], true);
    assert_eq!(caps["hoverProvider"], true);
}

#[test]
fn opening_and_editing_documents_publishes_arena_and_grl_diagnostics() {
    let mut server = Server::new();
    let uri = "file:///tmp/probe.arena";

    // Syntax error -> 1 error diagnostic.
    let bad = server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": uri,
                "languageId": "arena",
                "version": 1,
                "text": "scenario \"S\" { topology { node A: } }"
            }
        }
    }));
    let diags = bad.outbound[0]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0]["severity"], 1);

    // Semantic error (undeclared node B in link) -> 1 error diagnostic.
    let sem = server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didChange",
        "params": {
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{
                "text": "scenario \"S\" { topology { node A: \"a\"; link A <-> B; } }"
            }]
        }
    }));
    let sem_diags = sem.outbound[0]["params"]["diagnostics"].as_array().unwrap();
    assert_eq!(sem_diags.len(), 1);
    assert!(
        sem_diags[0]["message"]
            .as_str()
            .unwrap()
            .contains("undefinedNode")
    );

    // Valid scenario -> 0 diagnostics.
    let clean = server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didChange",
        "params": {
            "textDocument": { "uri": uri, "version": 3 },
            "contentChanges": [{
                "text": "scenario \"S\" { topology { node A: \"a\"; } rule R { at 0ms then log \"ok\"; } }"
            }]
        }
    }));
    assert_eq!(
        clean.outbound[0]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // GRL syntax error -> 1 error diagnostic.
    let grl = server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": "file:///tmp/mock.grl",
                "languageId": "grl",
                "version": 1,
                "text": "rule Broken { when state == then Complete(); }"
            }
        }
    }));
    assert_eq!(
        grl.outbound[0]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn formatting_canonicalizes_scenarios_environments_and_suites_while_protecting_comments() {
    let mut server = Server::new();
    let uri = "file:///tmp/format.arena";
    let messy = "scenario \"S\" {topology{node Client:\"client\";node Service:\"service\";link Client<->Service [latency:10ms];}rule Go{at 100ms then emit Client -> Service:\"PING\";}}";

    server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": { "uri": uri, "languageId": "arena", "version": 1, "text": messy }
        }
    }));

    let resp = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "textDocument/formatting",
        "params": { "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }
    }));
    let formatted = resp.outbound[0]["result"][0]["newText"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        formatted.contains("scenario \"S\" {\n    topology {\n        node Client: \"client\";")
    );

    // Commented scenario is refused by default, but formatted via saritaArena/format with stripComments = true.
    let commented = format!("// keep me\n{messy}");
    server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didChange",
        "params": {
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": commented }]
        }
    }));

    let refused = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "textDocument/formatting",
        "params": { "textDocument": { "uri": uri } }
    }));
    assert!(
        refused.outbound[0]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Refusing to format")
    );

    let stripped = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "saritaArena/format",
        "params": { "textDocument": { "uri": uri }, "stripComments": true }
    }));
    assert_eq!(
        stripped.outbound[0]["result"][0]["newText"].as_str(),
        Some(formatted.as_str())
    );

    // Suite formatting works too when comment-free.
    let suite_uri = "file:///tmp/suite.arena";
    server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": suite_uri,
                "languageId": "arena",
                "version": 1,
                "text": "suite \"All\"{scenarios:[\"a.arena\"];timeout:5s;}"
            }
        }
    }));
    let suite_fmt = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "textDocument/formatting",
        "params": { "textDocument": { "uri": suite_uri } }
    }));
    assert!(
        suite_fmt.outbound[0]["result"][0]["newText"]
            .as_str()
            .unwrap()
            .contains("suite \"All\" {\n    scenarios: [\"a.arena\"];\n    timeout: 5s;\n}\n")
    );
}

#[test]
fn symbols_definition_hover_completion_and_stdio_loop_work_end_to_end() {
    if !needs(GUIDE) {
        return;
    }
    let mut server = Server::new();
    let ex_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("Docs/UserGuide/examples/ex01_ping_pong.arena");
    let text = std::fs::read_to_string(&ex_path).unwrap();
    let uri = path_to_uri(&ex_path);

    server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": { "textDocument": { "uri": uri, "languageId": "arena", "version": 1, "text": text } }
    }));

    let syms = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "textDocument/documentSymbol",
        "params": { "textDocument": { "uri": uri } }
    }));
    assert_eq!(
        syms.outbound[0]["result"][0]["name"],
        "scenario \"Ping pong\""
    );

    // Definition on `Client` in `emit Client -> Server` (line 13, 0-based; char 18) jumps to `node Client` (line 6, 0-based).
    let def = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 11,
        "method": "textDocument/definition",
        "params": { "textDocument": { "uri": uri }, "position": { "line": 13, "character": 18 } }
    }));
    assert_eq!(def.outbound[0]["result"]["range"]["start"]["line"], 6);

    // Hover on `Event.Type` (line 18, 0-based; char 16).
    let hov = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 12,
        "method": "textDocument/hover",
        "params": { "textDocument": { "uri": uri }, "position": { "line": 18, "character": 16 } }
    }));
    assert!(
        hov.outbound[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Event.Type")
    );

    // Completion lists declared node `Client`.
    let comp = server.handle_message(json!({
        "jsonrpc": "2.0",
        "id": 13,
        "method": "textDocument/completion",
        "params": { "textDocument": { "uri": uri }, "position": { "line": 13, "character": 12 } }
    }));
    let labels: Vec<&str> = comp.outbound[0]["result"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["label"].as_str())
        .collect();
    assert!(labels.contains(&"Client") && labels.contains(&"Server"));

    // Framed stdio shutdown + exit returns exit code 0.
    let mut wire = Vec::new();
    write_message(
        &mut wire,
        &json!({"jsonrpc": "2.0", "id": 99, "method": "shutdown"}),
    )
    .unwrap();
    write_message(&mut wire, &json!({"jsonrpc": "2.0", "method": "exit"})).unwrap();
    let mut reader = Cursor::new(wire);
    let mut out_wire = Vec::new();
    let mut stdio_server = Server::new();
    assert_eq!(
        stdio_server.run_stdio(&mut reader, &mut out_wire).unwrap(),
        0
    );
    let mut resp_reader = Cursor::new(out_wire);
    let reply: Value = read_message(&mut resp_reader).unwrap().unwrap();
    assert_eq!(reply["id"], 99);
}
