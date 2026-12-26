// Copyright (c) 2026 the Sarita project authors

//! The interface's errors: `{ "error": { "kind": "...", "message": "...", "location": "file:line:column" | null } }`
//! with the HTTP status of the kind; a bad filter expression adds `position` (`{ parameter, offset, line, column,
//! expected }`).

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value as Json, json};

/// The kinds of error the interface answers with (`error.kind`), each with its HTTP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// 404: no such file, folder or endpoint.
    NotFound,
    /// 403: a path outside the root (absolute, `..`, a symlink pointing out), or a Host header that is not allowed.
    Forbidden,
    /// 401: the bearer token is missing or wrong.
    Unauthorized,
    /// 400: a request that cannot be understood (a bad parameter, a folder where a file is needed); 405 for a method
    /// the endpoint does not take.
    BadRequest,
    /// 413: a file or request body over its limit.
    TooLarge,
    /// 415: a file that is not UTF-8 text.
    Unsupported,
    /// 422: a file that is not what the endpoint reads (not a trace, not a report), with its location when known.
    Invalid,
}

impl ErrorKind {
    /// The kind as written in `error.kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::NotFound => "not_found",
            ErrorKind::Forbidden => "forbidden",
            ErrorKind::Unauthorized => "unauthorized",
            ErrorKind::BadRequest => "bad_request",
            ErrorKind::TooLarge => "too_large",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Invalid => "invalid",
        }
    }

    /// The HTTP status the kind is answered with.
    pub fn status(self) -> StatusCode {
        match self {
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Forbidden => StatusCode::FORBIDDEN,
            ErrorKind::Unauthorized => StatusCode::UNAUTHORIZED,
            ErrorKind::BadRequest => StatusCode::BAD_REQUEST,
            ErrorKind::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            ErrorKind::Unsupported => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ErrorKind::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
        }
    }
}

/// One error answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApiError {
    /// The kind.
    pub(crate) kind: ErrorKind,
    /// The status (the kind's, except 405 and 500).
    pub(crate) status: StatusCode,
    /// What went wrong, for people.
    pub(crate) message: String,
    /// `file:line:column` when the error is about a place in a file (for a filter expression: `where:line:column`,
    /// with the parameter's name).
    pub(crate) location: Option<String>,
    /// For a filter expression: `{ parameter, offset, line, column, expected }` (`error.position`, only then).
    pub(crate) position: Option<Json>,
}

impl ApiError {
    /// An error of `kind` with its own status.
    pub(crate) fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        ApiError {
            kind,
            status: kind.status(),
            message: message.into(),
            location: None,
            position: None,
        }
    }

    /// The same error at `location` (`file:line:column`).
    pub(crate) fn at(mut self, location: String) -> Self {
        self.location = Some(location);
        self
    }

    /// The same error answered with `status` instead of the kind's.
    pub(crate) fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }

    /// The same error with the position of a mistake in a filter expression.
    pub(crate) fn with_position(mut self, position: Json) -> Self {
        self.position = Some(position);
        self
    }

    /// The JSON body.
    pub(crate) fn to_json(&self) -> Json {
        let mut body = json!({ "kind": self.kind.as_str(), "message": self.message, "location": self.location });
        if let (Some(position), Some(object)) = (&self.position, body.as_object_mut()) {
            object.insert("position".into(), position.clone());
        }
        json!({ "error": body })
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.status, json_body(&self.to_json())).into_response();
        if self.kind == ErrorKind::Unauthorized {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}

/// A JSON body with its content type.
pub(crate) fn json_body(value: &Json) -> Response {
    json_text(value.to_string())
}

/// JSON text, as it is, with its content type.
pub(crate) fn json_text(text: String) -> Response {
    (
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        text,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_error_shape_has_kind_message_and_location() {
        let error = ApiError::new(ErrorKind::Invalid, "line 2: bad").at("t.jsonl:2:1".into());
        assert_eq!(
            error.to_json(),
            json!({ "error": { "kind": "invalid", "message": "line 2: bad", "location": "t.jsonl:2:1" } })
        );
        let plain = ApiError::new(ErrorKind::NotFound, "no");
        assert_eq!(plain.to_json()["error"]["location"], Json::Null);
        assert_eq!(plain.status, StatusCode::NOT_FOUND);
    }
}
