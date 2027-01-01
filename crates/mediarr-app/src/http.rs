//! HTTP boundary: versioned API, JSON errors and the embedded web interface.

use std::{sync::Arc, time::Instant};

use axum::{
    Json, Router,
    body::Body,
    extract::Request,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use rust_embed::Embed;
use serde::Serialize;

use crate::{dbcheck::DatabaseCheck, outbound::Fixture, settings::Settings, signin::SignIn};

/// The compiled web interface. Every file is part of the binary; nothing is read from disk.
#[derive(Embed)]
#[folder = "../../frontend/dist"]
struct Assets;

const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Liveness {
    Ok,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Health {
    status: Liveness,
}

/// Every code the API can answer with.
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ErrorCode {
    NotFound,
    MethodNotAllowed,
    RequestRefused,
    Unauthorized,
    InvalidRequest,
    RequestTimeout,
    TooManyAttempts,
    SignInStopped,
    InvalidCredentials,
    SignInUnavailable,
    SetupRequired,
    AlreadySetUp,
    AccountRefused,
    CheckRunning,
    NoSuchCheck,
    CheckUnavailable,
    ProwlarrNotSet,
    ProwlarrAddress,
    ProwlarrUnreachable,
    ProwlarrRefused,
    ProwlarrFailed,
    ProwlarrNotStored,
    MetadataNotSet,
    MetadataToken,
    MetadataUnreachable,
    MetadataRefused,
    MetadataFailed,
    MetadataNotStored,
    DownloadGone,
    DownloadClaimed,
    DownloadRefused,
    DownloadUnknown,
    DownloadUnsupported,
    DownloadFailed,
    DownloaderNotSet,
    DownloaderAddress,
    DownloaderRefused,
    DownloaderCategory,
    DownloaderUnreachable,
    DownloaderFailed,
    DownloaderNotStored,
    LibraryFull,
    LibraryNotStored,
    SearchBusy,
    SearchWaiting,
    SearchUnreachable,
    SearchTimedOut,
    SearchFailed,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct ErrorBody {
    code: ErrorCode,
    message: &'static str,
}

struct ApiError {
    status: StatusCode,
    code: ErrorCode,
    message: &'static str,
}

impl ApiError {
    const NOT_FOUND: Self = Self {
        status: StatusCode::NOT_FOUND,
        code: ErrorCode::NotFound,
        message: "This API endpoint does not exist.",
    };
    const METHOD_NOT_ALLOWED: Self = Self {
        status: StatusCode::METHOD_NOT_ALLOWED,
        code: ErrorCode::MethodNotAllowed,
        message: "This API endpoint does not support that method.",
    };
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let error = ErrorBody {
            code: self.code,
            message: self.message,
        };
        (self.status, no_store(), Json(ErrorEnvelope { error })).into_response()
    }
}

mod auto;
mod downloads;
mod library;
mod prowlarr;
mod search;
mod sign_in;
mod titles;

/// The development search fixture (ADR-014).
pub enum TestSearch {
    /// Not asked for.
    Off,
    /// Asked for, with its module not enabled.
    Offered,
    On(Arc<Fixture>),
}
pub fn router() -> Router {
    secured(with_fallbacks(public()))
}

/// What the server knows about itself once it has started.
#[derive(Debug, Clone, Copy)]
pub struct Facts {
    pub started: Instant,
    /// As read from the database at start.
    pub schema_version: u32,
}

/// Adds the session routes and the protected resources, for an opt-in only (ADR-007,
/// ADR-017).
/// `settings` are those read at start; no request reads them again.
pub fn router_with_sign_in(
    state: Arc<SignIn>,
    settings: &Settings,
    facts: Facts,
    check: DatabaseCheck,
    search: TestSearch,
) -> Router {
    let on_network = state.on_network();
    let hosts = Arc::clone(&state);
    let router =
        with_fallbacks(public().merge(sign_in::routes(state, settings, facts, check, search)));
    secured(if on_network {
        router.layer(middleware::from_fn_with_state(hosts, sign_in::known_hosts))
    } else {
        router
    })
}

fn public() -> Router {
    Router::new().route("/api/v1/health", get(health))
}

fn with_fallbacks(router: Router) -> Router {
    router
        .method_not_allowed_fallback(|| async { ApiError::METHOD_NOT_ALLOWED })
        .fallback(fallback)
}

fn secured(router: Router) -> Router {
    router.layer(middleware::from_fn(security_headers))
}

/// Liveness only: reveals nothing about configuration, version or host.
#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/health",
    responses((status = 200, description = "Running", body = Health)),
))]
async fn health() -> Response {
    (
        no_store(),
        Json(Health {
            status: Liveness::Ok,
        }),
    )
        .into_response()
}

fn no_store() -> [(header::HeaderName, &'static str); 1] {
    [(header::CACHE_CONTROL, "no-store")]
}

async fn fallback(method: Method, uri: Uri) -> Response {
    let path = uri.path();
    if is_api_path(path) {
        return ApiError::NOT_FOUND.into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
            "Method not allowed",
        )
            .into_response();
    }
    let asset = path.trim_start_matches('/');
    if let Some(response) = embedded(asset) {
        return response;
    }
    if is_page_path(path)
        && let Some(response) = embedded("index.html")
    {
        return response;
    }
    (StatusCode::NOT_FOUND, "Not found").into_response()
}

fn is_api_path(path: &str) -> bool {
    path.trim_start_matches('/')
        .split('/')
        .next()
        .is_some_and(|segment| segment.eq_ignore_ascii_case("api"))
}

/// Page routes use a narrow alphabet, so file names, encoded paths and traversal
/// attempts get a 404 instead of a misleading page.
fn is_page_path(path: &str) -> bool {
    let is_asset = path == "/assets" || path.starts_with("/assets/");
    !is_asset
        && !path.contains("//")
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_'))
}

fn embedded(name: &str) -> Option<Response> {
    let file = Assets::get(name)?;
    // Vite puts a content hash in every name under assets/.
    let cache = if name.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let headers = [
        (header::CONTENT_TYPE, content_type(name)),
        (header::CACHE_CONTROL, cache),
    ];
    Some((headers, Body::from(file.data)).into_response())
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers: &mut HeaderMap = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    async fn send(method: &str, path: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::ACCEPT, "text/html")
            .body(Body::empty())
            .unwrap();
        let (parts, body) = router().oneshot(request).await.unwrap().into_parts();
        let body = body.collect().await.unwrap().to_bytes().to_vec();
        (parts.status, parts.headers, body)
    }

    fn json_body(headers: &HeaderMap, body: &[u8]) -> Value {
        assert_eq!(headers[header::CONTENT_TYPE], "application/json");
        serde_json::from_slice(body).unwrap()
    }

    #[tokio::test]
    async fn health_returns_only_the_status() {
        let (status, headers, body) = send("GET", "/api/v1/health").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(json_body(&headers, &body), json!({"status": "ok"}));

        let (status, _, body) = send("HEAD", "/api/v1/health").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.is_empty());
    }

    #[tokio::test]
    async fn unknown_api_paths_return_json_for_every_method() {
        for path in [
            "/api",
            "/api/",
            "/api/v1",
            "/api/v1/missing",
            "/api/v1/health/",
            "/API/v1/missing",
            "//api/v1/health",
        ] {
            for method in ["GET", "POST", "DELETE"] {
                let (status, headers, body) = send(method, path).await;
                assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
                assert_eq!(json_body(&headers, &body)["error"]["code"], "not_found");
            }
        }
    }

    #[tokio::test]
    async fn unsupported_api_methods_return_json_and_allowed_methods() {
        for method in ["POST", "PUT", "DELETE", "OPTIONS"] {
            let (status, headers, body) = send(method, "/api/v1/health").await;
            assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
            assert_eq!(headers[header::ALLOW], "GET,HEAD");
            assert_eq!(
                json_body(&headers, &body)["error"]["code"],
                "method_not_allowed"
            );
        }
    }

    #[tokio::test]
    async fn pages_return_the_interface() {
        for path in ["/", "/settings", "/libraries/movies"] {
            let (status, headers, body) = send("GET", path).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
            assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
            assert!(String::from_utf8(body).unwrap().contains("id=\"app\""));
        }
        let (status, headers, _) = send("POST", "/").await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(headers[header::ALLOW], "GET, HEAD");
    }

    #[tokio::test]
    async fn every_embedded_file_is_served_with_a_known_type() {
        let mut hashed = 0;
        for name in Assets::iter() {
            let (status, headers, body) = send("GET", &format!("/{name}")).await;
            assert_eq!(status, StatusCode::OK, "{name}");
            assert_ne!(
                headers[header::CONTENT_TYPE],
                "application/octet-stream",
                "{name}"
            );
            assert_eq!(body, Assets::get(&name).unwrap().data.as_ref());
            if name.starts_with("assets/") {
                hashed += 1;
                assert_eq!(
                    headers[header::CACHE_CONTROL],
                    "public, max-age=31536000, immutable"
                );
            }
        }
        assert!(hashed >= 2, "expected a script and a stylesheet");
    }

    #[tokio::test]
    async fn missing_files_and_traversal_are_not_found() {
        for path in [
            "/assets",
            "/assets/",
            "/assets/missing.js",
            "/assets/missing",
            "/missing.txt",
            "/../Cargo.toml",
            "/assets/../../../Cargo.toml",
            "/%2e%2e/Cargo.toml",
            "/..%2f..%2fCargo.toml",
            "/..%5c..%5cCargo.toml",
            "/%61pi/v1/health",
            "/C:/Windows/win.ini",
            "//etc/passwd",
        ] {
            let (status, headers, body) = send("GET", path).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_ne!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
            assert_eq!(body, b"Not found", "{path}");
        }
    }

    #[tokio::test]
    async fn every_response_has_security_headers() {
        for (method, path) in [
            ("GET", "/"),
            ("GET", "/api/v1/health"),
            ("POST", "/api/v1/health"),
            ("GET", "/api/missing"),
            ("GET", "/missing.txt"),
        ] {
            let (_, headers, _) = send(method, path).await;
            assert_eq!(
                headers[header::CONTENT_SECURITY_POLICY],
                CONTENT_SECURITY_POLICY
            );
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
        }
    }
}
