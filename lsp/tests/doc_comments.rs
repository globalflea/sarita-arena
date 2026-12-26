// Copyright (c) 2026 the Sarita project authors

//! Documentation comments (`///`, `/** … */`) in formatting, hover and completion.

use sarita_arena_lsp::Server;
use serde_json::{Value, json};

const SCENARIO: &str = "/// # Start-up
///
/// The panel reports *ready* first.
scenario \"Start-up\" {
    description: \"Ready within a second\"
    topology {
        /// The operator's panel.
        node Panel: \"panel\";
        node Service: \"service\";
        role Tester {
            /// Asks once.
            rule Ask { at 1ms then log \"ask\"; }
        }
        link Panel <-> Service;
    }
    /// Both are up.
    barrier \"up\" requires [Panel, Service] timeout 1s;
    /**
     * Announces itself **once**.
     */
    rule Announce \"Says ready\" {
        at 100ms then emit Panel -> Service: \"READY\";
    }
    rule Quiet { at 200ms then log \"up\"; }
}
";

fn request(uri: &str, text: &str, method: &str, extra: Value) -> Value {
    let mut server = Server::new();
    server.handle_message(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": { "textDocument": { "uri": uri, "languageId": "arena", "version": 1, "text": text } }
    }));
    let mut params = extra;
    params["textDocument"] = json!({ "uri": uri });
    let out = server.handle_message(json!({
        "jsonrpc": "2.0", "id": 1, "method": method, "params": params
    }));
    out.outbound[0].clone()
}

/// The hover text with the cursor on the first `name` of the first line that contains `on_line`.
fn hover(text: &str, on_line: &str, name: &str) -> Option<String> {
    let (line, content) = text
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(on_line))
        .unwrap();
    let character = content.find(name).unwrap() + 1;
    let position = json!({ "position": { "line": line, "character": character } });
    let reply = request(
        "file:///tmp/doc.arena",
        text,
        "textDocument/hover",
        position,
    );
    reply["result"]["contents"]["value"]
        .as_str()
        .map(str::to_owned)
}

fn format(text: &str) -> Value {
    request(
        "file:///tmp/doc.arena",
        text,
        "textDocument/formatting",
        json!({}),
    )
}

#[test]
fn a_file_with_only_attached_documentation_is_formatted_and_keeps_it() {
    let reply = format(SCENARIO);
    let printed = reply["result"][0]["newText"].as_str().unwrap();
    assert!(printed.starts_with(
        "/// # Start-up\n///\n/// The panel reports *ready* first.\nscenario \"Start-up\" {\n"
    ));
    assert!(printed.contains("    /// Announces itself **once**.\n    rule Announce"));
    assert_eq!(format(printed)["result"], json!([]));
}

#[test]
fn ordinary_and_unattached_comments_are_still_refused_with_their_place() {
    let ordinary = SCENARIO.replace("    /// Both are up.", "    //// Both are up.");
    let message = format(&ordinary)["error"]["message"].to_string();
    assert!(
        message.contains("it contains comments (first at line 16, column 5)"),
        "{message}"
    );
    let unattached = format!("{SCENARIO}/// Nothing follows.\n");
    let message = format(&unattached)["error"]["message"].to_string();
    assert!(
        message.contains("a documentation comment that is not directly before a declaration"),
        "{message}"
    );
}

#[test]
fn hovering_a_documented_name_shows_its_documentation() {
    let shown = |on_line, name| hover(SCENARIO, on_line, name).unwrap();
    assert_eq!(
        shown("scenario \"", "Start-up"),
        "**scenario** `Start-up` — Ready within a second\n\n---\n\n# Start-up\n\nThe panel reports *ready* first."
    );
    let panel = "**node** `Panel`: `\"panel\"`\n\n---\n\nThe operator's panel.";
    assert_eq!(shown("node Panel", "Panel"), panel);
    assert_eq!(shown("emit Panel", "Panel"), panel);
    assert!(shown("rule Ask", "Ask").ends_with("\n\nAsks once."));
    assert!(shown("barrier \"up\"", "up").ends_with("\n\nBoth are up."));
    assert_eq!(
        shown("rule Announce", "Announce"),
        "**rule** `Announce` — Says ready\n\n---\n\nAnnounces itself **once**."
    );
}

#[test]
fn hovering_a_name_without_documentation_is_unchanged() {
    assert_eq!(
        hover(SCENARIO, "node Service", "Service").unwrap(),
        "**node** `Service`: `\"service\"`"
    );
    assert_eq!(hover(SCENARIO, "log \"up\"", "up"), None);
}

#[test]
fn environments_their_components_and_suites_show_their_documentation() {
    let env = "/// Local machine.\nenvironment \"local\" {\n    /// Under test.\n    uut Service { protocol: \"http\"; url: \"http://127.0.0.1:1\"; }\n}\n";
    assert_eq!(
        hover(env, "environment", "local").unwrap(),
        "**environment** `local`\n\n---\n\nLocal machine."
    );
    assert_eq!(
        hover(env, "uut", "Service").unwrap(),
        "**uut** `Service`\n\n---\n\nUnder test."
    );
    let suite = "/// Every night.\nsuite \"All\" { scenarios: [\"a.arena\"]; }\n";
    assert_eq!(
        hover(suite, "suite", "All").unwrap(),
        "**suite** `All`\n\n---\n\nEvery night."
    );
}

#[test]
fn completion_items_carry_the_documentation() {
    let position = json!({ "position": { "line": 0, "character": 0 } });
    let reply = request(
        "file:///tmp/doc.arena",
        SCENARIO,
        "textDocument/completion",
        position,
    );
    let items = reply["result"].as_array().unwrap();
    let panel = items.iter().find(|i| i["label"] == "Panel").unwrap();
    assert_eq!(panel["documentation"], "The operator's panel.");
}
