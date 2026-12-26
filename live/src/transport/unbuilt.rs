// Copyright (c) 2026 the Sarita project authors

//! The stand-in for HTTP in a build without the Cargo feature `http`: real nodes are reached over HTTP, so a
//! message of the run to one cannot be sent; it is reported, never dropped without a word.

use std::collections::BTreeSet;

use sarita_arena::run::Message;

use super::{BoxFuture, Outlet, Transport};
use crate::LiveError;
use crate::bridge::{MockReply, Reply};

/// A protocol this build was made without, in place of its transport: it reaches the real nodes the protocol would
/// have reached, and reports every message to them as a `LIVE_ERROR` naming the protocol and the Cargo feature.
pub(crate) struct Unbuilt {
    /// `HTTP`.
    pub(crate) protocol: &'static str,
    /// `http`.
    pub(crate) feature: &'static str,
    /// The real nodes it stands for.
    pub(crate) nodes: BTreeSet<String>,
}

impl Transport for Unbuilt {
    fn hosts(&self, _node: &str) -> bool {
        false
    }

    fn reaches(&self, node: &str) -> bool {
        self.nodes.contains(node)
    }

    fn answers(&self, _reply: &Reply) -> bool {
        false
    }

    fn deliver<'a>(&'a mut self, message: Message, out: &'a mut Outlet) -> BoxFuture<'a, ()> {
        let text = format!(
            "cannot send {} to {}: real nodes are reached over {}",
            message.event_type,
            message.target,
            LiveError::not_in_build(self.protocol, self.feature)
        );
        out.error(message.target, text);
        Box::pin(async {})
    }

    fn reply<'a>(&'a mut self, _: Reply, _: MockReply, _: &'a mut Outlet) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn turn_away(&mut self, reply: Reply, _answer: MockReply) -> Option<Reply> {
        Some(reply)
    }

    fn connected<'a>(&'a mut self, _node: &'a str, _up: bool) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn finish(&mut self) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async { Vec::new() })
    }

    fn close(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}
