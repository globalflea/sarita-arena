// Copyright (c) 2026 the Sarita project authors

//! Query parameters, decoded as `application/x-www-form-urlencoded` (`+` is a space, `%XX` a byte; the result must
//! be UTF-8). The first occurrence of a name counts.

use std::borrow::Cow;

use percent_encoding::percent_decode_str;

use crate::error::{ApiError, ErrorKind};

/// A request's decoded query parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Query {
    pairs: Vec<(String, String)>,
}

impl Query {
    /// Decodes the query part of a URI (`None`: no query).
    ///
    /// # Errors
    /// `bad_request` when a name or value is not UTF-8 once decoded.
    pub(crate) fn parse(raw: Option<&str>) -> Result<Query, ApiError> {
        let mut pairs = Vec::new();
        for pair in raw.unwrap_or_default().split('&').filter(|p| !p.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            pairs.push((decode(name)?, decode(value)?));
        }
        Ok(Query { pairs })
    }

    /// The value of `name`, if given.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The value of `name`; `bad_request` when it is missing or empty.
    pub(crate) fn required(&self, name: &str) -> Result<&str, ApiError> {
        self.get(name).filter(|v| !v.is_empty()).ok_or_else(|| {
            ApiError::new(
                ErrorKind::BadRequest,
                format!("the parameter '{name}' is required"),
            )
        })
    }

    /// The value of `name` when given and not empty (an empty filter is no filter).
    pub(crate) fn non_empty(&self, name: &str) -> Option<String> {
        self.get(name).filter(|v| !v.is_empty()).map(str::to_owned)
    }

    /// `name` as a whole number (`default` when missing).
    pub(crate) fn number(&self, name: &str, default: usize) -> Result<usize, ApiError> {
        match self.get(name) {
            None => Ok(default),
            Some(text) => text.parse().map_err(|_| {
                ApiError::new(
                    ErrorKind::BadRequest,
                    format!("the parameter '{name}' must be a whole number, not '{text}'"),
                )
            }),
        }
    }
}

fn decode(text: &str) -> Result<String, ApiError> {
    let spaced = text.replace('+', " ");
    percent_decode_str(&spaced)
        .decode_utf8()
        .map(Cow::into_owned)
        .map_err(|_| {
            ApiError::new(
                ErrorKind::BadRequest,
                "a query parameter is not UTF-8 once decoded",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_values_are_decoded() {
        let query = Query::parse(Some("path=sub%2Fa%20b.jsonl&text=x+y&flag&path=second")).unwrap();
        assert_eq!(query.get("path"), Some("sub/a b.jsonl"));
        assert_eq!(query.get("text"), Some("x y"));
        assert_eq!(query.get("flag"), Some(""));
        assert_eq!(query.get("none"), None);
        assert_eq!(
            Query::parse(Some("p=%2e%2e%2Fx")).unwrap().get("p"),
            Some("../x")
        );
        assert_eq!(Query::parse(Some("p=%C3%A9")).unwrap().get("p"), Some("é"));
        assert_eq!(Query::parse(None).unwrap(), Query::default());
    }

    #[test]
    fn bad_encodings_and_numbers_are_bad_requests() {
        assert_eq!(
            Query::parse(Some("p=%FF")).unwrap_err().kind,
            ErrorKind::BadRequest
        );
        let query = Query::parse(Some("offset=-1&limit=ten&empty=")).unwrap();
        assert_eq!(
            query.number("offset", 0).unwrap_err().kind,
            ErrorKind::BadRequest
        );
        assert_eq!(
            query.number("limit", 0).unwrap_err().kind,
            ErrorKind::BadRequest
        );
        assert_eq!(query.number("missing", 7).unwrap(), 7);
        assert_eq!(
            query.required("empty").unwrap_err().kind,
            ErrorKind::BadRequest
        );
        assert_eq!(query.non_empty("empty"), None);
    }
}
