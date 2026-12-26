// Copyright (c) 2026 the Sarita project authors

//! A mock's answers that are not its rules' own: the answer to a request no rule answered, and the failure of a
//! second answer to one request.

use std::collections::BTreeMap;

use crate::run::Effect;
use crate::value::{Object, Value};

/// The type of the message a live run delivers to a mock when a client closed the connection on which its request
/// to the mock was waiting.
pub const CLIENT_GAVE_UP: &str = "CLIENT_GAVE_UP";

/// `NoAnswer()` (`close` false) or `CloseConnection()` for the current input: the effect, or the failure when the
/// input is no request or the request already has its answer.
pub(super) fn withhold(
    request: Option<&crate::run::Request>,
    input: &str,
    answered: &mut Option<&'static str>,
    close: bool,
) -> Effect {
    let name = if close { "CloseConnection" } else { "NoAnswer" };
    match (request, *answered) {
        (None, _) => Effect::Fail(format!(
            "{name}: the current input ({input}) expects no reply"
        )),
        (Some(request), Some(first)) => twice(request, name, first),
        (Some(_), None) => {
            *answered = Some(name);
            if close {
                Effect::CloseConnection
            } else {
                Effect::NoAnswer
            }
        }
    }
}

/// The failure of a second answer to one request.
pub(super) fn twice(request: &crate::run::Request, effect: &str, first: &str) -> Effect {
    Effect::Fail(format!(
        "{effect}: request #{} already has its answer ({first}); a request gets one of Respond, NoAnswer or \
         CloseConnection",
        request.exchange
    ))
}

/// The answer to a request no rule answered (or whose run failed): an `UNHANDLED_INPUT` frame and a response
/// with `status`, so the requester is never left waiting.
pub(super) fn unanswered(
    state: &str,
    request: &crate::run::Request,
    reason: &str,
    status: i64,
) -> [Effect; 2] {
    let input = Object::from([
        ("method".to_owned(), Value::from(request.method.as_str())),
        ("path".to_owned(), Value::from(request.path.as_str())),
    ]);
    let body = Value::Object(Object::from([
        ("error".to_owned(), Value::from(reason)),
        ("state".to_owned(), Value::from(state)),
        ("input".to_owned(), Value::Object(input)),
    ]));
    [
        Effect::Unhandled(body.canonical_json()),
        Effect::Respond {
            status,
            headers: BTreeMap::new(),
            body,
            delay: crate::VirtualTime::ZERO,
        },
    ]
}
