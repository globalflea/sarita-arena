// Copyright (c) 2026 the Sarita project authors

//! `--adapter-log <file>`: every message of every adapter session, one line each, in the order Arena sent or read
//! them: `<seconds since the log was opened, 6 decimals> <adapter> <direction> <message>`, the direction `→` for
//! Arena to the adapter and `←` for the adapter to Arena. The message is its Rust debug form (prost's generated
//! types; maps are `BTreeMap`s, so the form is deterministic; strings are quoted and escaped, so a message is one
//! line); a message from an adapter starts with its `seq` and `at_us` (and `held_us` when not 0). The token in
//! `Hello` is written `<redacted>`. One thread writes the file; the lines reach it over a channel, so no session
//! ever waits for the disk.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use super::proto::{FromAdapter, from_arena};
use crate::env::Secret;

enum Line {
    Text(String),
    Close,
}

/// A handle for writing lines to the adapter log.
#[derive(Debug, Clone)]
pub(crate) struct AdapterLog {
    lines: Sender<Line>,
    opened: Instant,
}

/// The adapter log's file and writer thread: dropping it writes what is still queued and closes the file.
pub struct AdapterLogFile {
    log: AdapterLog,
    writer: Option<JoinHandle<()>>,
}

impl AdapterLogFile {
    /// Creates (or empties) `path` and starts the writer.
    pub fn create(path: &Path) -> std::io::Result<AdapterLogFile> {
        let mut file = BufWriter::new(File::create(path)?);
        let (lines, received) = channel::<Line>();
        let writer = std::thread::Builder::new()
            .name("arena-adapter-log".into())
            .spawn(move || {
                while let Ok(Line::Text(text)) = received.recv() {
                    let _ = writeln!(file, "{text}");
                    let _ = file.flush();
                }
            })?;
        Ok(AdapterLogFile {
            log: AdapterLog {
                lines,
                opened: Instant::now(),
            },
            writer: Some(writer),
        })
    }

    /// A handle for the sessions.
    pub(crate) fn handle(&self) -> AdapterLog {
        self.log.clone()
    }
}

impl Drop for AdapterLogFile {
    fn drop(&mut self) {
        let _ = self.log.lines.send(Line::Close);
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

impl AdapterLog {
    fn write(&self, adapter: &str, arrow: &str, text: &str) {
        let seconds = self.opened.elapsed().as_secs_f64();
        let line = format!("{seconds:.6} {adapter} {arrow} {text}");
        let _ = self.lines.send(Line::Text(line));
    }

    /// A message Arena sends to `adapter` (the token redacted).
    pub(crate) fn sent(&self, adapter: &str, message: &from_arena::Message, token: &Secret) {
        let text = match message {
            from_arena::Message::Hello(hello) if !hello.token.is_empty() => {
                let mut shown = hello.clone();
                shown.token = "<redacted>".into();
                format!("{:?}", from_arena::Message::Hello(shown))
            }
            other => format!("{other:?}"),
        };
        self.write(adapter, "→", &token.redact(&text));
    }

    /// A message read from `adapter` (the token redacted, should the adapter repeat it).
    pub(crate) fn received(&self, adapter: &str, message: &FromAdapter, token: &Secret) {
        let body = match &message.message {
            Some(inner) => format!("{inner:?}"),
            None => "(empty)".to_owned(),
        };
        let held = match message.held_us {
            0 => String::new(),
            held => format!(" held_us={held}"),
        };
        let text = format!("seq={} at_us={}{held} {body}", message.seq, message.at_us);
        self.write(adapter, "←", &token.redact(&text));
    }

    /// Something about the session that is not a message (the link failed, the stream ended).
    pub(crate) fn note(&self, adapter: &str, text: &str, token: &Secret) {
        self.write(adapter, "·", &token.redact(text));
    }
}
