// Copyright (c) 2026 the Sarita project authors

//! One session at a time. A session's nodes are listeners on fixed ports and clients with fixed MQTT topics; two
//! runs at once would collide on them (or, worse, take each other's traffic), so a second session is refused with
//! the run that holds the adapter. The slot is taken at `Hello` and given back when the session ends, however it
//! ends (`Finish`, Arena gone, a failed start).

use std::sync::{Arc, Mutex, PoisonError};

/// The slot shared by all sessions of one server.
#[derive(Debug, Clone, Default)]
pub(crate) struct Gate(Arc<Mutex<Option<String>>>);

impl Gate {
    /// Takes the slot for `run`, or says which run holds it.
    pub(crate) fn enter(&self, run: &str) -> Result<Pass, String> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(holder) = slot.as_ref() {
            return Err(format!(
                "busy: this adapter serves one session at a time, and run {holder} is in progress"
            ));
        }
        *slot = Some(run.to_owned());
        Ok(Pass(self.clone()))
    }
}

/// The slot, held until dropped.
#[derive(Debug)]
pub(crate) struct Pass(Gate);

impl Drop for Pass {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::Gate;

    #[test]
    fn a_second_session_waits_for_the_first_to_end() {
        let gate = Gate::default();
        let first = gate.enter("a").unwrap();
        assert!(
            gate.enter("b")
                .unwrap_err()
                .contains("run a is in progress")
        );
        drop(first);
        assert!(gate.enter("b").is_ok());
    }
}
