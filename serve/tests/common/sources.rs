// Copyright (c) 2026 the Sarita project authors

//! What the catalogue tests serve: a specification and a protocol pack.

use std::path::Path;

use serde_json::Value as Json;

use super::fixture;

/// A specification that refers to a file in another folder under the root.
pub const SERVICE: &str = r##"openapi: 3.0.0
info: { title: Service, version: 1.2.3 }
paths:
  /items:
    post:
      operationId: createItem
      tags: [items]
      requestBody: { content: { application/json: { schema: { $ref: "../common/item.yaml#/Item" } } } }
  /status:
    get: { summary: Whether it is up }
"##;
/// A description that imports one from another folder under the root.
pub const PACK: &str = "protocol \"levels\" { endian: big; bits: msb_first; transport: udp; message: M; }\n\
    import \"../../common/part.awire\";\nmessage M { part: Part }\n";

/// Writes a file under `root`, with its folders.
pub fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The fixture with a specification and a pack, each of which refers to a file in `common/`.
pub fn sources(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let (base, root) = fixture(name);
    write(&root, "api/service.yaml", SERVICE);
    write(
        &root,
        "common/item.yaml",
        "Item: { type: object, properties: { z: { type: string }, a: { type: integer } } }",
    );
    write(&root, "common/part.awire", "struct Part { level: u8 }\n");
    write(&root, "Protocols/levels/protocol.awire", PACK);
    (base, root)
}

/// The body field of the first entry.
pub fn body(catalogue: &Json) -> &Json {
    let fields = catalogue["entries"][0]["fields"].as_array().unwrap();
    fields.iter().find(|f| f["in"] == "body").unwrap()
}
