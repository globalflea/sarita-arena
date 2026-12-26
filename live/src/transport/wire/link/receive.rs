// Copyright (c) 2026 the Sarita project authors

//! What comes from a unit over TCP: its messages, bytes that are none, and the end of the connection.

use super::super::origin::Closed;
use super::{Connection, Link};

impl Link {
    /// Takes every whole message off the bytes that have come.
    pub(super) fn take(&mut self) {
        let Some(Connection { origin, .. }) = &self.connection else {
            return;
        };
        let talk = &mut self.talk;
        let problem = self.reader.stream(&mut self.buffer, |decoded, own| {
            talk.received(decoded, own, origin);
        });
        if let Some(problem) = problem {
            self.talk.malformed(problem, &self.buffer, origin);
            self.disconnect(Closed::ByArena);
        }
    }

    /// The unit closed the connection, or it failed.
    pub(super) fn ended(&mut self, error: Option<std::io::Error>) {
        if let Some(Connection { origin, .. }) = &self.connection
            && let Some(problem) = self.reader.cut(&self.buffer)
        {
            self.talk.malformed(problem, &self.buffer, origin);
        }
        self.disconnect(error.map_or(Closed::ByUnit, |error| Closed::Failed(error.to_string())));
    }
}
