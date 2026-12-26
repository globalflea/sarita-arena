// Copyright (c) 2026 the Sarita project authors

//! Filter expressions in requests (`where=`, `highlight=`) and `/filter`, which checks one without a trace. A bad
//! expression answers 400 (`bad_request`) with `location` `<parameter>:<line>:<column>` and `position` `{ parameter,
//! offset, line, column, expected }`.

use sarita_arena::filter::Filter;
use serde_json::{Value as Json, json};

use crate::error::{ApiError, ErrorKind};
use crate::query::Query;

/// The filter in parameter `name`, when given and not empty.
///
/// # Errors
/// `bad_request` with the mistake's position.
pub(crate) fn param(query: &Query, name: &str) -> Result<Option<Filter>, ApiError> {
    let Some(text) = query.non_empty(name) else {
        return Ok(None);
    };
    Filter::parse(&text).map(Some).map_err(|error| {
        ApiError::new(
            ErrorKind::BadRequest,
            format!("the parameter '{name}' is not a filter expression: {error}"),
        )
        .at(format!("{name}:{}:{}", error.line, error.column))
        .with_position(json!({
            "parameter": name,
            "offset": error.offset,
            "line": error.line,
            "column": error.column,
            "expected": error.expected,
        }))
    })
}

/// `/filter?where=EXPR`: `{ normalized, ast }`.
///
/// # Errors
/// `bad_request` for a missing or bad expression.
pub(crate) fn check(query: &Query) -> Result<Json, ApiError> {
    let filter = param(query, "where")?
        .ok_or_else(|| ApiError::new(ErrorKind::BadRequest, "the parameter 'where' is required"))?;
    Ok(json!({ "normalized": filter.to_string(), "ast": filter.to_json() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_expression_is_a_bad_request_with_its_position() {
        let query = Query::parse(Some("where=n+%3D+1+and+typo+%3D+2")).unwrap();
        let error = check(&query).unwrap_err();
        assert_eq!(error.kind, ErrorKind::BadRequest);
        assert_eq!(error.location.as_deref(), Some("where:1:11"));
        let body = error.to_json();
        assert_eq!(body["error"]["position"]["offset"], 10);
        assert_eq!(body["error"]["position"]["parameter"], "where");
        assert!(body["error"]["position"]["expected"].is_string());
        let good = check(&Query::parse(Some("where=N+%3D+1")).ok().unwrap_or_default());
        assert!(good.is_err());
        let fine = check(&Query::parse(Some("where=n%3D1")).unwrap()).unwrap();
        assert_eq!(fine["normalized"], "n = 1");
        assert_eq!(fine["ast"]["field"], "n");
        assert_eq!(
            param(&Query::parse(Some("where=")).unwrap(), "where").unwrap(),
            None
        );
    }
}
