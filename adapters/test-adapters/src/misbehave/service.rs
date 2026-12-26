// Copyright (c) 2026 the Sarita project authors

//! The misbehaving adapter's own gRPC service (generated with the garbage codec): the library's session around
//! [`Misbehaving`], its stream rewritten on the way out.

use sarita_arena_adapter::proto::{self, FromAdapter, FromArena, from_adapter};
use sarita_arena_adapter::{About, Adapter, SessionStream, session};
use tokio::sync::{mpsc, watch};
use tokio_stream::StreamExt;
use tonic::{Request, Response, Status, Streaming};

use super::{Injected, Misbehaving, Mode};
use crate::echo::{Echo, EchoSettings};
use crate::proto::wire::adapter_server;

/// The misbehaving adapter's gRPC service.
#[derive(Debug, Clone, Copy)]
pub struct Service(pub Mode);

#[tonic::async_trait]
impl adapter_server::Adapter for Service {
    type SessionStream = SessionStream;

    async fn session(
        &self,
        request: Request<Streaming<FromArena>>,
    ) -> Result<Response<SessionStream>, Status> {
        let mode = self.0;
        if mode == Mode::Silent {
            return Ok(Response::new(Box::pin(tokio_stream::pending())));
        }
        let (inject, injected) = mpsc::channel(64);
        let about = About {
            name: "echo-adapter".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            token: None,
        };
        let (stop_tx, stop) = watch::channel(false);
        let library = session(
            Misbehaving::new(mode, inject),
            about,
            request.into_inner(),
            stop,
        );
        let (out, stream) = mpsc::channel(256);
        tokio::spawn(rewrite(mode, library, injected, out, stop_tx));
        Ok(Response::new(Box::pin(
            tokio_stream::wrappers::ReceiverStream::new(stream),
        )))
    }

    async fn describe(
        &self,
        _request: Request<proto::DescribeRequest>,
    ) -> Result<Response<proto::Description>, Status> {
        // What Welcome says (the echo adapter's), so `adapter check` finds only the mode's own fault.
        let echo = Echo::new(EchoSettings::default());
        Ok(Response::new(proto::Description {
            name: "echo-adapter".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            capabilities: echo.capabilities().to_wire(),
            protocol_minor: 0,
        }))
    }
}

/// The library's stream on its way out: injected messages added, `Pong`s dropped in `no-pong`, `seq` renumbered.
async fn rewrite(
    mode: Mode,
    mut library: SessionStream,
    mut injected: mpsc::Receiver<Injected>,
    out: mpsc::Sender<Result<FromAdapter, Status>>,
    _stop: watch::Sender<bool>,
) {
    let (mut seq, mut at_us) = (0u64, 0u64);
    loop {
        let (mut message, renumber) = tokio::select! {
            next = library.next() => match next {
                Some(Ok(message)) => (message, true),
                _ => break,
            },
            Some(injected) = injected.recv() => match injected {
                Injected::Raw(raw) => (raw, false),
                Injected::Message(message) => {
                    (FromAdapter { seq: 0, at_us, held_us: 0, message: Some(message) }, true)
                }
            },
        };
        let pong = matches!(message.message, Some(from_adapter::Message::Pong(_)));
        if mode == Mode::NoPong && pong {
            continue;
        }
        if renumber {
            seq = seq.saturating_add(1);
            message.seq = seq;
        }
        at_us = message.at_us;
        if out.send(Ok(message)).await.is_err() {
            break;
        }
    }
}
