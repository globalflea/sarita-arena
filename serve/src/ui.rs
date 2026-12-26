// Copyright (c) 2026 the Sarita project authors

//! The web interface's files, served at `/`: the set embedded at build time (`build.rs`: `web/dist`, or a
//! placeholder page) or one given by the embedder (tests). Hashed assets under `assets/` are cached for good,
//! everything else is revalidated; an unknown path outside `assets/` answers `index.html` (client-side routing). The
//! security headers every answer carries are here too.

use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

use crate::error::{ApiError, ErrorKind};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/ui_files.rs"));
}

/// The Content-Security-Policy of every answer: the built interface loads its scripts, styles, images and fonts from
/// the runner only and talks to nothing else; no inline script or style, no plug-ins, no framing.
pub(crate) const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
img-src 'self'; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; \
frame-ancestors 'none'";
/// The cache policy of a hashed asset (its name changes when its content does).
pub(crate) const IMMUTABLE: &str = "public, max-age=31536000, immutable";
/// The cache policy of everything else (`index.html` above all): always revalidated.
pub(crate) const NO_CACHE: &str = "no-cache";
/// The folder of Vite's hashed assets.
const ASSETS: &str = "assets/";

/// A set of files for the web interface. It must hold `index.html`.
#[derive(Debug, Clone, Copy)]
pub struct UiFiles {
    files: &'static [(&'static str, &'static [u8])],
    built: bool,
}

impl UiFiles {
    /// The files embedded at build time: the built interface (`web/dist`) when it existed, else the placeholder page.
    pub fn embedded() -> UiFiles {
        UiFiles {
            files: embedded::FILES,
            built: embedded::BUILT,
        }
    }

    /// A set given by the embedder: (path below `/` with `/` separators, contents); `index.html` is the fallback.
    pub fn from_static(files: &'static [(&'static str, &'static [u8])]) -> UiFiles {
        UiFiles { files, built: true }
    }

    /// Whether this is a built interface (false for the placeholder page).
    pub fn is_built(&self) -> bool {
        self.built
    }

    fn get(&self, path: &str) -> Option<&'static [u8]> {
        self.files
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| *bytes)
    }

    /// The answer to a request outside `/api`.
    pub(crate) fn answer(&self, method: &Method, uri: &Uri) -> Response {
        if method != Method::GET && method != Method::HEAD {
            return ApiError::new(ErrorKind::BadRequest, "the web interface answers GET only")
                .with_status(StatusCode::METHOD_NOT_ALLOWED)
                .into_response();
        }
        let path = uri.path().trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };
        if let Some(bytes) = self.get(path) {
            return file(path, bytes);
        }
        if path.starts_with(ASSETS) {
            // A missing hashed asset is an error, never the page: a script must not be answered with HTML.
            return ApiError::new(ErrorKind::NotFound, format!("no such file: /{path}"))
                .into_response();
        }
        match self.get("index.html") {
            Some(bytes) => file("index.html", bytes),
            None => ApiError::new(ErrorKind::NotFound, "the web interface has no index.html")
                .into_response(),
        }
    }
}

/// A file with its content type and cache policy.
fn file(path: &str, bytes: &'static [u8]) -> Response {
    let cache = if path.starts_with(ASSETS) {
        IMMUTABLE
    } else {
        NO_CACHE
    };
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(content_type(path)),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
        ],
        bytes,
    )
        .into_response()
}

/// The content type of a file, by its extension.
pub(crate) fn content_type(path: &str) -> &'static str {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Adds the security headers to every answer (the interface's, the API's and the guard's refusals).
pub(crate) async fn security_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types_follow_the_extension() {
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(
            content_type("assets/index-1a2b.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            content_type("assets/index-1a2b.CSS"),
            "text/css; charset=utf-8"
        );
        assert_eq!(content_type("favicon.svg"), "image/svg+xml");
        assert_eq!(content_type("LICENSE"), "application/octet-stream");
    }

    #[test]
    fn the_embedded_set_always_has_an_index_page() {
        let ui = UiFiles::embedded();
        let index = ui.get("index.html").unwrap_or_default();
        assert!(std::str::from_utf8(index).is_ok_and(|text| text.contains("<html")));
        if !ui.is_built() {
            assert!(String::from_utf8_lossy(index).contains("npm run build"));
        }
    }

    #[test]
    fn the_policy_allows_only_the_runner_itself() {
        assert!(CONTENT_SECURITY_POLICY.starts_with("default-src 'self';"));
        assert!(!CONTENT_SECURITY_POLICY.contains("unsafe"));
        assert!(!CONTENT_SECURITY_POLICY.contains("data:"));
    }
}
