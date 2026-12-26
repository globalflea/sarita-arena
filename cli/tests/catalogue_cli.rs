// Copyright (c) 2026 the Sarita project authors

//! `contract catalogue` and `protocols --catalogue`: the text, the JSON, the filter, and the exit codes.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

/// Exit code, standard output, standard error of the tool, started in the workspace.
fn tool(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
        .env_remove("SARITA_ARENA_PROTOCOLS")
        .output()
        .expect("start the tool");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let code = output.status.code().unwrap_or(-1);
    (code, text(&output.stdout), text(&output.stderr))
}

fn write(name: &str, file: &str, text: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("arena-catalogue-{}-{name}", std::process::id()));
    let path = folder.join(file);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("scratch folder");
    std::fs::write(&path, text).expect("write");
    path
}

const SERVICE: &str = r#"openapi: 3.0.0
info: { title: Service, version: "2" }
paths:
  /items/{id}:
    put:
      operationId: changeItem
      tags: [items]
      summary: Change an item
      parameters: [{ name: id, in: path, required: true, schema: { type: integer, minimum: 1, maximum: 9 } }]
      requestBody:
        content:
          application/json:
            schema:
              type: object
              required: [state]
              properties:
                state: { type: string, enum: [open, closed], default: open }
                either: { oneOf: [{ type: string }] }
      responses: { "204": { description: Done } }
  /status:
    get: { responses: { "200": { description: Up } } }
"#;

#[test]
fn an_openapi_file_is_listed_with_its_fields() {
    let file = write("text", "service.yaml", SERVICE);
    let file = file.to_str().expect("UTF-8");
    let (code, out, err) = tool(&["contract", "catalogue", file]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let expected = "Service 2: 2 messages
items:
  changeItem  (PUT /items/{id})  Change an item
      path id: integer, required, 1 to 9
      body: object
      body state: string, required, open|closed, default open
      body either: any, raw: a form cannot show 'oneOf'
      answers: 204
without a tag:
  GET /status
      answers: 200
";
    assert_eq!(out, expected);
    let (code, out, _) = tool(&[
        "contract",
        "catalogue",
        file,
        "--filter",
        "CHANGE",
        "--json",
    ]);
    let catalogue: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!((code, &catalogue["total"]), (0, &json!(1)));
    assert_eq!(catalogue["entries"][0]["id"], "changeItem");
}

#[test]
fn a_file_without_a_catalogue_is_exit_code_2() {
    let file = write("old", "old.yaml", "swagger: '2.0'");
    let (code, out, _) = tool(&["contract", "catalogue", file.to_str().expect("UTF-8")]);
    assert!(
        code == 2 && out.contains("is Swagger 2.0; the catalogue reads"),
        "{code} {out}"
    );
    for args in [
        &["contract", "catalogue", "none.yaml"][..],
        &["contract", "catalogue"],
        &["contract", "catalogue", "a", "--node", "b"],
    ] {
        assert_eq!(tool(args).0, 2, "{args:?}");
    }
}

#[cfg(feature = "live")]
#[test]
fn a_described_protocol_is_listed_with_its_fields() {
    let (code, out, err) = tool(&[
        "protocols",
        "--catalogue",
        "modbus-tcp",
        "--filter",
        "Request/WriteSingle",
    ]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let expected = "modbus-tcp: 1 message
  Request/WriteSingle  (request)
      body: object, required
      body header: object, required
      body header.transaction: integer, 0 to 65535
      body header.protocol: integer, always 0, 0 to 65535
      body header.length: integer, computed (length), 0 to 65535
      body header.unit: integer, required, 0 to 255
      body function: integer, 0 to 255, default 6
      body body: object, required, WriteSingle by function
      body body.address: integer, required, 0 to 65535
      body body.value: integer, required, 0 to 65535
      answers: ReadHoldingResponse, WriteSingle, Refusal, Response
";
    assert_eq!(out, expected);
    let (code, out, _) = tool(&["protocols", "--catalogue", "report-stream", "--json"]);
    let catalogue: Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!((code, &catalogue["entries"][0]["id"]), (0, &json!("Block")));
}

#[cfg(feature = "live")]
#[test]
fn a_protocol_without_a_usable_description_is_refused() {
    let broken = write("packs", "broken/protocol.awire", "protocol \"broken\" {");
    let packs = broken
        .ancestors()
        .nth(2)
        .and_then(Path::to_str)
        .expect("UTF-8");
    for (name, code, message) in [
        ("none", 2, "no protocol pack is called 'none' (known: "),
        ("broken", 1, "protocol.awire:1:"),
    ] {
        let (found, out, err) = tool(&["protocols", "--protocols", packs, "--catalogue", name]);
        assert_eq!((found, out.as_str()), (code, ""), "{err}");
        assert!(err.contains(message), "{err}");
    }
    assert_eq!(tool(&["protocols", "--filter", "x"]).0, 2);
}

#[cfg(feature = "http")]
#[test]
fn a_built_in_protocol_has_no_catalogue() {
    let (code, _, err) = tool(&["protocols", "--catalogue", "http"]);
    assert!(
        code == 2 && err.contains("'http' has no description"),
        "{err}"
    );
}
