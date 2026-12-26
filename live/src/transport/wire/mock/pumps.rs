// Copyright (c) 2026 the Sarita project authors

//! The two tasks of each connection to a mock over TCP, which only move bytes: one in, one out.

use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc::{Receiver, Sender};

use super::super::WRITE;
use super::super::link::not_taken;
use super::super::voice::Voice;

/// The size of one read.
const READ: usize = 16 * 1024;

/// What a connection's own tasks tell the mock's.
pub(super) enum Event {
    Read(Vec<u8>),
    /// The client closed the connection, or it failed.
    Ended(Option<String>),
}

/// A message on its way out, and the frame of its delivery.
pub(super) struct Outgoing {
    pub(super) bytes: Vec<u8>,
    pub(super) frame: Option<u64>,
}

/// Hands on what the client sends until it closes the connection.
pub(super) async fn read(mut half: OwnedReadHalf, number: u64, tell: Sender<(u64, Event)>) {
    loop {
        let mut bytes = Vec::with_capacity(READ);
        let event = match half.read_buf(&mut bytes).await {
            Ok(0) => Event::Ended(None),
            Ok(_) => Event::Read(bytes),
            Err(error) => Event::Ended(Some(error.to_string())),
        };
        let over = matches!(event, Event::Ended(_));
        if tell.send((number, event)).await.is_err() || over {
            return;
        }
    }
}

/// Writes what is in `queue` until it is closed, and then closes the connection.
pub(super) async fn write(
    mut half: OwnedWriteHalf,
    mut queue: Receiver<Outgoing>,
    voice: Arc<Voice>,
    number: u64,
    tell: Sender<(u64, Event)>,
) {
    while let Some(Outgoing { bytes, frame }) = queue.recv().await {
        let problem = match tokio::time::timeout(WRITE, half.write_all(&bytes)).await {
            Ok(Ok(())) => {
                voice.wrote(frame, &bytes);
                continue;
            }
            Ok(Err(error)) => error.to_string(),
            Err(_) => not_taken(),
        };
        let _ = tell.send((number, Event::Ended(Some(problem)))).await;
        return;
    }
}
