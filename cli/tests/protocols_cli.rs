// Copyright (c) 2026 the Sarita project authors

//! `protocols`: the listing as text and as JSON, the search path, what is wrong with packs, and the exit codes; and
//! `--protocols` of a live run.

#![cfg(all(feature = "http", feature = "mqtt", feature = "adapter"))]

use std::path::{Path, PathBuf};
use std::process::Command;

/// Exit code, standard output, standard error of the tool in `dir`, with the variable's value if one is given.
fn tool_with(args: &[&str], dir: &Path, listed: Option<&str>) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"));
    command.args(args).current_dir(dir);
    command.env_remove("SARITA_ARENA_PROTOCOLS");
    if let Some(listed) = listed {
        command.env("SARITA_ARENA_PROTOCOLS", listed);
    }
    let output = command.output().expect("start the tool");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        output.status.code().unwrap_or(-1),
        text(&output.stdout),
        text(&output.stderr),
    )
}

fn tool(args: &[&str], dir: &Path) -> (i32, String, String) {
    tool_with(args, dir, None)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arena-protocols-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch folder");
    std::fs::canonicalize(dir).expect("scratch folder")
}

fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
    std::fs::write(path, text).expect("write");
}

fn description(dir: &Path, folder: &str, name: &str) {
    let text = format!(
        "protocol \"{name}\" {{ endian: big; bits: msb_first; transport: udp; message: M; }}\nmessage M {{ x: u8 }}\n"
    );
    write(dir, &format!("{folder}/protocol.awire"), &text);
}

/// The first line of each pack.
fn heads(out: &str) -> Vec<&str> {
    out.lines().filter(|l| !l.starts_with(' ')).collect()
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

#[test]
fn the_workspace_has_two_built_in_protocols_and_two_descriptions() {
    let (code, out, err) = tool(&["protocols"], &workspace());
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(
        out,
        "http: built in
   from:                 this build (Cargo feature `http`)
   carries:              mock (`listen`), proxy (`listen`), uut (`url`)
   settings:             mock (none), proxy (none), uut (`ready`, `reset`, `events`)
   request and answer:   a method, a path and a body, answered with a status
   unsolicited messages: a POST to the uut's `events` path
   readiness probe:      `ready`: a request answered 2xx
   reset:                `reset`: a request answered 2xx
mqtt: built in
   from:                 this build (Cargo feature `mqtt`)
   carries:              mock (`url`)
   settings:             mock (`version`, `commands`, `events`, `replies`, `qos`)
   request and answer:   a message on the `commands` topic, answered on its response topic or on `replies`
   unsolicited messages: a message on the `events` topic
   readiness probe:      none
   reset:                none
modbus-tcp: description, valid
   from:                 Protocols/modbus-tcp/protocol.awire
   carries:              mock (`listen`), uut (`url`)
   transport:            tcp
   messages:             ReadHoldingRequest, ReadHoldingResponse, WriteSingle, Refusal
   settings:             mock (`bytes`), uut (`receiver`, `bytes`)
   request and answer:   Request, answered with Response, paired by 'transaction'
   unsolicited messages: none
   readiness probe:      a connection accepted within `readyTimeout`
   reset:                none
report-stream: description, valid
   from:                 Protocols/report-stream/protocol.awire
   carries:              mock (`listen`, `url`), uut (`url`, `listen`)
   transport:            udp
   messages:             Block
   settings:             mock (`bytes`), uut (`receiver`, `bytes`)
   request and answer:   none
   unsolicited messages: Block, one or more in a datagram
   readiness probe:      none
   reset:                none
"
    );
}

#[test]
fn json_lists_the_same_packs() {
    let (code, out, err) = tool(&["protocols", "--json"], &workspace());
    assert_eq!((code, err.as_str()), (0, ""));
    let list: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    let packs = list["packs"].as_array().expect("packs");
    let of = |key: &str| -> Vec<&str> { packs.iter().filter_map(|p| p[key].as_str()).collect() };
    assert_eq!(of("name"), ["http", "mqtt", "modbus-tcp", "report-stream"]);
    assert_eq!(
        of("kind"),
        ["built in", "built in", "description", "description"]
    );
    assert_eq!(packs[2]["valid"], true);
    assert_eq!(packs[2]["transport"], "tcp");
    assert_eq!(packs[3]["messages"], serde_json::json!(["Block"]));
    assert!(packs[1]["provides"]["readinessProbe"].is_null());
    let http = serde_json::json!({ "mock": [], "proxy": [], "uut": ["ready", "reset", "events"] });
    assert_eq!(packs[0]["settings"], http);
    let mqtt = serde_json::json!({ "mock": ["version", "commands", "events", "replies", "qos"] });
    assert_eq!(packs[1]["settings"], mqtt);
    let described = serde_json::json!({ "mock": ["bytes"], "uut": ["receiver", "bytes"] });
    assert_eq!(packs[2]["settings"], described);
    assert_eq!(list["problems"], serde_json::json!([]));
}

#[test]
fn the_folders_are_searched_in_the_documented_order() {
    let dir = scratch("order");
    description(&dir, "Protocols/p", "current");
    description(&dir, "envs/Protocols/p", "beside");
    description(&dir, "listed/p", "listed");
    description(&dir, "one/p", "first");
    description(&dir, "two/p", "second");
    write(
        &dir,
        "envs/e.arena",
        "environment \"e\" {\n    adapter Link { start: \"a-program --token secret\"; }\n    adapter Far { connect: \"tls://10.0.0.1:7000\"; }\n}\n",
    );
    let args = [
        "protocols",
        "--protocols",
        "two",
        "--protocols",
        "one",
        "--env",
        "envs/e.arena",
    ];
    let (code, out, err) = tool_with(&args, &dir, Some("listed"));
    assert_eq!((code, err.as_str()), (0, ""));
    let names: Vec<&str> = heads(&out)
        .iter()
        .filter_map(|l| l.split(':').next())
        .collect();
    assert_eq!(
        names,
        [
            "http", "mqtt", "Link", "Far", "second", "first", "listed", "beside", "current"
        ]
    );
    assert!(out.contains("envs/e.arena:2:5 (`start`)"), "{out}");
    assert!(out.contains("envs/e.arena:3:5 (`connect`)"), "{out}");
    assert!(!out.contains("secret"), "{out}");
    let settings =
        "settings:             `config { }`, which the adapter checks, and `reset` on a uut";
    assert_eq!(out.matches(settings).count(), 2, "{out}");
}

#[test]
fn what_is_wrong_with_packs_is_shown_with_exit_code_1() {
    let dir = scratch("wrong");
    write(
        &dir,
        "Protocols/bad/protocol.awire",
        "protocol \"bad\" { endian: big; bits: msb_first; transport: udp; message: M; }\nmessage M { x: u65 }\n",
    );
    description(&dir, "Protocols/c", "same");
    let (code, out, err) = tool(&["protocols"], &dir);
    assert_eq!((code, err.as_str()), (1, ""));
    let shown = "bad: description, invalid
   from:                 Protocols/bad/protocol.awire
   ❌ Protocols/bad/protocol.awire:2:16: the width of `u65` is out of range (expected 1 to 64 bits)
      message M { x: u65 }
                     ^
   1 mistake in 'Protocols/bad/protocol.awire'
";
    assert!(out.contains(shown), "{out}");
    let (code, out, _) = tool(&["protocols", "--json"], &dir);
    assert_eq!(code, 1);
    let list: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(list["packs"][2]["valid"], false);
    let error = list["packs"][2]["errors"][0].as_str().unwrap_or_default();
    assert!(
        error.starts_with("Protocols/bad/protocol.awire:2:16: "),
        "{error}"
    );
    description(&dir, "more/d", "same");
    std::fs::remove_dir_all(dir.join("Protocols/bad")).expect("remove");
    let (code, _, err) = tool(&["protocols", "--protocols", "more"], &dir);
    assert_eq!(code, 1);
    assert_eq!(
        err,
        "❌ two protocol packs are called 'same': more/d and Protocols/c\n"
    );
}

#[test]
fn missing_folders_and_bad_usage_are_exit_code_2() {
    let dir = scratch("usage");
    for (args, text) in [
        (
            vec!["protocols", "--protocols", "gone"],
            "cannot read the folder of protocol packs 'gone' (--protocols): ",
        ),
        (vec!["protocols", "--env", "gone.arena"], "cannot read "),
        (
            vec!["protocols", "more"],
            "unexpected argument for 'protocols': more",
        ),
        (
            vec!["protocols", "--jsn"],
            "Unknown option for 'protocols': --jsn",
        ),
        (
            vec!["protocols", "--env"],
            "Missing value for --env of 'protocols'",
        ),
    ] {
        let (code, out, err) = tool(&args, &dir);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}");
        assert!(err.contains(text), "'{text}' not in '{err}'");
    }
}

#[test]
fn a_live_run_looks_in_the_folders_it_is_given() {
    let dir = scratch("run");
    description(&dir, "packs/p", "described");
    write(
        &dir,
        "s.arena",
        r#"scenario "S" { topology { node Service: "uut"; } rule Go { at 10ms then expect that 1 == 1; } }"#,
    );
    write(
        &dir,
        "e.arena",
        r#"environment "e" { uut Service { url: "tcp://127.0.0.1:9"; protocol: "described"; } }"#,
    );
    write(
        &dir,
        "suite.arena",
        r#"suite "T" { environment: "e.arena"; scenarios: "s.arena"; }"#,
    );
    for command in [
        vec!["run", "s.arena", "--env", "e.arena"],
        vec!["suite", "suite.arena"],
    ] {
        let (code, out, _) = tool(&command, &dir);
        assert_eq!(code, 2, "{out}");
        assert!(
            out.contains("e.arena:1:59: uut Service: no protocol pack is called 'described'"),
            "{out}"
        );
        let mut given = command.clone();
        given.extend(["--protocols", "packs"]);
        let (code, out, _) = tool(&given, &dir);
        assert_eq!(code, 2, "{out}");
        assert!(
            out.contains("a described protocol over UDP needs `udp://host:port`"),
            "{out}"
        );
    }
    let (code, out, _) = tool(&["run", "s.arena", "--protocols", "packs"], &dir);
    assert_eq!(code, 2);
    assert!(
        out.contains("--protocols needs a live run (--env)"),
        "{out}"
    );
}
