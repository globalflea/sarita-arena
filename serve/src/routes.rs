// Copyright (c) 2026 the Sarita project authors

//! The routes: thin handlers that decode the query, run the synchronous work on Tokio's blocking pool and answer
//! JSON; the web interface at `/` with its client-side routing fallback. Order: the `/api/v1` routes, then a JSON 404
//! for anything else under `/api`, then the interface for every other path. Every answer passes the guard first and
//! carries the security headers.

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, any, get};
use serde_json::Value as Json;

use crate::catalogue;
use crate::error::{ApiError, ErrorKind, json_body, json_text};
use crate::files;
use crate::filter;
use crate::guard::{self, Guard};
use crate::query::Query;
use crate::root::Root;
use crate::sources;
use crate::trace::{self, TraceQuery};
use crate::ui::{self, UiFiles};

/// What every handler shares: the root, the `/info` answer (made once at start) and the interface's files.
#[derive(Debug, Clone)]
pub(crate) struct AppState {
    /// The root folder.
    pub(crate) root: Arc<Root>,
    /// The `/info` answer.
    pub(crate) info: Arc<Json>,
    /// The web interface's files.
    pub(crate) ui: UiFiles,
}

/// The application: the routes of interface version 1, JSON 404s for the rest of `/api`, and the web interface for
/// every other path; behind the guard, with the security headers on every answer (refusals included).
pub(crate) fn router(state: AppState, guard: Arc<Guard>) -> Router {
    Router::new()
        .route("/api/v1/info", only_get(get(info)))
        .route("/api/v1/files", only_get(get(list)))
        .route("/api/v1/file", only_get(get(file)))
        .route("/api/v1/trace", only_get(get(trace_page)))
        .route("/api/v1/frame", only_get(get(trace_frame)))
        .route("/api/v1/report", only_get(get(report)))
        .route("/api/v1/filter", only_get(get(filter_check)))
        .route("/api/v1/catalogue", only_get(get(catalogue_of)))
        .route(
            "/api/v1/catalogue/sources",
            only_get(get(catalogue_sources)),
        )
        .route("/api", any(not_found))
        .route("/api/", any(not_found))
        .route("/api/{*rest}", any(not_found))
        .fallback(interface)
        .with_state(state)
        .layer(middleware::from_fn_with_state(guard, guard::check))
        .layer(middleware::map_response(ui::security_headers))
}

fn only_get(route: MethodRouter<AppState>) -> MethodRouter<AppState> {
    route.fallback(not_allowed)
}

async fn interface(State(state): State<AppState>, method: Method, uri: Uri) -> Response {
    state.ui.answer(&method, &uri)
}

async fn info(State(state): State<AppState>) -> Response {
    json_body(&state.info)
}

async fn list(State(state): State<AppState>, uri: Uri) -> Response {
    blocking(move || {
        let query = Query::parse(uri.query())?;
        files::list(&state.root, query.get("dir").unwrap_or_default()).map(|json| json_body(&json))
    })
    .await
}

async fn file(State(state): State<AppState>, uri: Uri) -> Response {
    blocking(move || {
        let query = Query::parse(uri.query())?;
        files::file(&state.root, query.required("path")?).map(|json| json_body(&json))
    })
    .await
}

async fn trace_page(State(state): State<AppState>, uri: Uri) -> Response {
    blocking(move || {
        let request = TraceQuery::from_query(&Query::parse(uri.query())?)?;
        trace::page(&state.root, &request).map(|json| json_body(&json))
    })
    .await
}

async fn trace_frame(State(state): State<AppState>, uri: Uri) -> Response {
    blocking(move || {
        trace::one(&state.root, &Query::parse(uri.query())?).map(|json| json_body(&json))
    })
    .await
}

async fn report(State(state): State<AppState>, uri: Uri) -> Response {
    blocking(move || {
        let query = Query::parse(uri.query())?;
        files::report(&state.root, query.required("path")?).map(json_text)
    })
    .await
}

async fn filter_check(uri: Uri) -> Response {
    match Query::parse(uri.query()).and_then(|query| filter::check(&query)) {
        Ok(json) => json_body(&json),
        Err(error) => error.into_response(),
    }
}

async fn catalogue_of(State(state): State<AppState>, uri: Uri) -> Response {
    blocking(move || {
        catalogue::answer(&state.root, &Query::parse(uri.query())?).map(|json| json_body(&json))
    })
    .await
}

async fn catalogue_sources(State(state): State<AppState>) -> Response {
    blocking(move || Ok(json_body(&sources::list(&state.root)))).await
}

async fn not_found(uri: Uri) -> ApiError {
    ApiError::new(
        ErrorKind::NotFound,
        format!("no such endpoint: {}", uri.path()),
    )
}

async fn not_allowed() -> ApiError {
    ApiError::new(ErrorKind::BadRequest, "this endpoint answers GET only")
        .with_status(StatusCode::METHOD_NOT_ALLOWED)
}

/// Runs file work on the blocking pool; a panic there (none is expected) answers 500.
async fn blocking(work: impl FnOnce() -> Result<Response, ApiError> + Send + 'static) -> Response {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => error.into_response(),
        Err(_) => ApiError::new(ErrorKind::Invalid, "the request failed inside the server")
            .with_status(StatusCode::INTERNAL_SERVER_ERROR)
            .into_response(),
    }
}
