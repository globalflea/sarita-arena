// Copyright (c) 2026 the Sarita project authors

//! A `shell` action: the command runs as the `stop:` and `startAgain:` commands of a `uut` do (`/bin/sh -c`, stdin
//! closed, its own process group registered for interruption, output in a temporary file, SIGTERM then SIGKILL to
//! the group at the limit), in the folder of the file the action is written in. Its result: `exit`, `exitSignal`,
//! `output` (at most [`OUTPUT_LIMIT`] bytes; the rest is dropped and `truncated` is true), `json` (the output parsed,
//! when it is JSON and complete), `took`, `tookMs`.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sarita_arena::run::ActionOutcome;
use sarita_arena::value::{Object, Value, decode_json};
use tokio::sync::watch;

use crate::interrupts::InterruptHandle;
use crate::process::command::{Place, run_group};

/// The most output a `shell` action's result keeps: 1 MiB.
pub(crate) const OUTPUT_LIMIT: usize = 1024 * 1024;

/// Runs `command` in `cwd` within `limit` (or until `stop`).
pub(super) async fn run_shell(
    command: String,
    cwd: Option<PathBuf>,
    limit: Duration,
    interrupts: Option<InterruptHandle>,
    stop: watch::Receiver<bool>,
) -> ActionOutcome {
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let file = std::env::temp_dir().join(format!(
        "arena-action-{}-{random:016x}.log",
        std::process::id()
    ));
    let env = BTreeMap::new();
    let place = Place {
        cwd: cwd.as_deref(),
        env: &env,
    };
    let run = run_group(
        &command,
        &place,
        limit,
        interrupts.as_ref(),
        &file,
        Some(stop),
    )
    .await;
    let (output, truncated) = read_bounded(&file);
    let _ = std::fs::remove_file(&file);
    let run = match run {
        Ok(run) => run,
        Err(error) => return ActionOutcome::Failed(error),
    };
    let Some(ended) = run.ended else {
        return ActionOutcome::Overrun;
    };
    let mut value = Object::from([
        (
            "exit".to_owned(),
            ended
                .code
                .map_or(Value::Null, |c| Value::Integer(i64::from(c))),
        ),
        (
            "exitSignal".to_owned(),
            ended.signal_name().map_or(Value::Null, Value::String),
        ),
        ("truncated".to_owned(), Value::Boolean(truncated)),
    ]);
    if !truncated && let Ok(json) = decode_json(output.trim().as_bytes()) {
        value.insert("json".into(), json);
    }
    value.insert("output".into(), Value::String(output));
    super::add_took(&mut value, run.took);
    ActionOutcome::Done(value)
}

/// The file's first [`OUTPUT_LIMIT`] bytes as text (invalid UTF-8 replaced), and whether there was more.
fn read_bounded(file: &Path) -> (String, bool) {
    let mut bytes = Vec::new();
    if let Ok(opened) = std::fs::File::open(file) {
        let limit = u64::try_from(OUTPUT_LIMIT)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        let _ = opened.take(limit).read_to_end(&mut bytes);
    }
    let truncated = bytes.len() > OUTPUT_LIMIT;
    bytes.truncate(OUTPUT_LIMIT);
    (String::from_utf8_lossy(&bytes).into_owned(), truncated)
}
