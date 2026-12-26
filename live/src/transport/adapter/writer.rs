// Copyright (c) 2026 the Sarita project authors

//! A link's writer task: moves the messages queued by [`Outbound`](super::wire::Outbound) into the gRPC call's
//! stream, in order. It is the only part of a link that waits for the adapter, so the dispatcher never does: a link
//! whose adapter stops reading stalls only its own writer, and after [`SEND_LIMIT`] without room the link is
//! declared not reading (the reader then reports it and ends the session). The task ends when every `Outbound` is
//! gone (the call's stream then ends) or when the call has ended.

use tokio::sync::mpsc;

use super::proto::FromArena;
use super::wire::SEND_LIMIT;

/// Writes `link` into `call` until either ends, or until a message finds no room for [`SEND_LIMIT`].
pub(crate) async fn write(
    mut link: mpsc::Receiver<FromArena>,
    call: mpsc::Sender<FromArena>,
    failures: mpsc::UnboundedSender<String>,
) {
    while let Some(message) = link.recv().await {
        match call.send_timeout(message, SEND_LIMIT).await {
            Ok(()) => {}
            Err(mpsc::error::SendTimeoutError::Timeout(_)) => {
                let reason = format!(
                    "the adapter stopped reading (no room for a message for {} s)",
                    SEND_LIMIT.as_secs()
                );
                let _ = failures.send(reason);
                return;
            }
            // The call has ended: the reader reports why.
            Err(mpsc::error::SendTimeoutError::Closed(_)) => return,
        }
    }
}
