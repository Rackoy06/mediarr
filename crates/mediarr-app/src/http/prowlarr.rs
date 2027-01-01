//! The administrator's Prowlarr connection and search (ADR-018). The key is accepted and
//! never given back.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[cfg(test)]
use super::ErrorEnvelope;
use super::{
    ErrorCode, no_store,
    sign_in::{INVALID_REQUEST, error, read, session},
};
use crate::{
    downloads::Downloads,
    outbound::{self, MAX_QUERY},
    prowlarr::{Error, Prowlarr},
    signin::SignIn,
};

/// The routes need the sign-in as state, and share one connection.
pub(super) fn routes(prowlarr: Arc<Prowlarr>, downloads: Arc<Downloads>) -> Router<Arc<SignIn>> {
    let (seen, saved, removed, searched) = (
        Arc::clone(&prowlarr),
        Arc::clone(&prowlarr),
        Arc::clone(&prowlarr),
        prowlarr,
    );
    Router::new()
        .route(
            "/api/v1/prowlarr",
            get(move |state, headers| connection(state, headers, Arc::clone(&seen)))
                .post(move |state, request| connect(state, request, Arc::clone(&saved)))
                .delete(move |state, headers| forget(state, headers, Arc::clone(&removed))),
        )
        .route(
            "/api/v1/search",
            post(move |state, request| {
                search(
                    state,
                    request,
                    Arc::clone(&searched),
                    Arc::clone(&downloads),
                )
            }),
        )
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Connection {
    /// Where Prowlarr is, or nothing before it is connected.
    #[cfg_attr(test, schema(required = true))]
    url: Option<String>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    /// Such as `http://prowlarr:9696`.
    url: String,
    /// Required every time, so that a saved key is never sent to a new address.
    api_key: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Connected {
    url: String,
    version: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    /// 1 to 256 bytes once surrounding spaces are removed, without control characters.
    query: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Results {
    releases: Vec<Release>,
}

/// No link, address or identifier.
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Release {
    title: String,
    indexer: String,
    /// Bytes, as text, because it need not fit exactly in a JavaScript number.
    #[cfg_attr(test, schema(required = true))]
    size: Option<String>,
    #[cfg_attr(test, schema(required = true))]
    seeders: Option<u32>,
    /// Others still downloading it.
    #[cfg_attr(test, schema(required = true))]
    leechers: Option<u32>,
    #[cfg_attr(test, schema(required = true))]
    age_days: Option<u32>,
    /// To send it to the download client. Null where that cannot be done.
    #[cfg_attr(test, schema(required = true))]
    id: Option<String>,
}

fn failed(problem: Error) -> Response {
    use outbound::Error as Out;
    let bad = StatusCode::BAD_GATEWAY;
    let (status, code, message) = match problem {
        Error::NotSet => (
            StatusCode::CONFLICT,
            ErrorCode::ProwlarrNotSet,
            "Connect Prowlarr first.",
        ),
        Error::Address | Error::Outbound(Out::Address) => (
            StatusCode::BAD_REQUEST,
            ErrorCode::ProwlarrAddress,
            "Use Prowlarr's address on your network, such as http://prowlarr:9696 or http://192.168.1.10:9696, with its API key. localhost does not work from a container.",
        ),
        Error::Busy | Error::Outbound(Out::Busy) => (
            StatusCode::CONFLICT,
            ErrorCode::SearchBusy,
            "Prowlarr is already being asked. Try again in a moment.",
        ),
        Error::NotStored => (
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::ProwlarrNotStored,
            "The connection could not be saved. See Mediarr's log.",
        ),
        Error::Outbound(Out::Waiting(seconds)) => {
            let mut response = super::sign_in::error(
                StatusCode::TOO_MANY_REQUESTS,
                ErrorCode::SearchWaiting,
                "Prowlarr failed a request. Wait, then try again.",
            )
            .into_response();
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, seconds.into());
            return response;
        }
        Error::Outbound(Out::Resolve | Out::Connect | Out::Tls) => (
            bad,
            ErrorCode::ProwlarrUnreachable,
            "Prowlarr could not be reached. Check the address, and that both containers share a network.",
        ),
        Error::Outbound(Out::Refused(_)) => (
            bad,
            ErrorCode::ProwlarrRefused,
            "Prowlarr refused the API key. Copy it again from Prowlarr's Settings, General.",
        ),
        Error::Outbound(Out::Timeout) => (
            StatusCode::GATEWAY_TIMEOUT,
            ErrorCode::SearchTimedOut,
            "Prowlarr took too long.",
        ),
        Error::Outbound(_) => (
            bad,
            ErrorCode::ProwlarrFailed,
            "That did not answer as Prowlarr does. Check the address, including any URL base.",
        ),
    };
    error(status, code, message).into_response()
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/prowlarr",
    security(("session" = [])),
    responses(
        (status = 200, description = "The saved address, never the key", body = Connection),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
pub(super) async fn connection(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    prowlarr: Arc<Prowlarr>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let url = prowlarr.url();
    (no_store(), Json(Connection { url })).into_response()
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/prowlarr",
    description = "Asks Prowlarr for its status and saves the address and key if it answers.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Connect,
    responses(
        (status = 200, description = "Connected and saved", body = Connected),
        (status = 400, description = "Error: invalid_request, prowlarr_address", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 502, description = "Error: prowlarr_unreachable, prowlarr_refused, prowlarr_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: prowlarr_not_stored", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn connect(
    State(state): State<Arc<SignIn>>,
    request: Request,
    prowlarr: Arc<Prowlarr>,
) -> Response {
    let (parts, body) = request.into_parts();
    let headers: HeaderMap = parts.headers;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let entered: Connect = match read(body).await {
        Ok(entered) => entered,
        Err(error) => return error.into_response(),
    };
    let key = Zeroizing::new(entered.api_key);
    // The body may have taken seconds, and the session may have ended meanwhile.
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match prowlarr.connect(&entered.url, key).await {
        Ok(version) => {
            let url = prowlarr.url().unwrap_or_default();
            (no_store(), Json(Connected { url, version })).into_response()
        }
        Err(problem) => failed(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/prowlarr",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 204, description = "The address and key are removed"),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 503, description = "Error: prowlarr_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn forget(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    prowlarr: Arc<Prowlarr>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match prowlarr.forget().await {
        Ok(()) => (StatusCode::NO_CONTENT, no_store()).into_response(),
        Err(problem) => failed(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/search",
    description = "Asks the connected Prowlarr. Nothing is downloaded or stored.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Query,
    responses(
        (status = 200, description = "What Prowlarr listed", body = Results),
        (status = 400, description = "Error: invalid_request, prowlarr_address", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: prowlarr_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: prowlarr_unreachable, prowlarr_refused, prowlarr_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn search(
    State(state): State<Arc<SignIn>>,
    request: Request,
    prowlarr: Arc<Prowlarr>,
    downloads: Arc<Downloads>,
) -> Response {
    let (parts, body) = request.into_parts();
    let headers: HeaderMap = parts.headers;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let asked: Query = match read(body).await {
        Ok(asked) => asked,
        Err(error) => return error.into_response(),
    };
    let text = asked.query.trim();
    if text.is_empty() || text.len() > MAX_QUERY || text.chars().any(char::is_control) {
        return INVALID_REQUEST.into_response();
    }
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let found = prowlarr.search(text).await;
    // Signing out while it ran withholds the answer.
    let token = match session(&state, &headers) {
        Ok(token) => token,
        Err(error) => return error.into_response(),
    };
    match found {
        Ok(found) => {
            let releases = found
                .into_iter()
                .map(|release| Release {
                    title: release.title,
                    indexer: release.indexer,
                    size: release.size.map(|size| size.to_string()),
                    seeders: release.seeders,
                    leechers: release.leechers,
                    age_days: release.age_days,
                    id: release
                        .link
                        .and_then(|link| downloads.offer(token, link, release.sort)),
                })
                .collect();
            (no_store(), Json(Results { releases })).into_response()
        }
        Err(problem) => failed(problem),
    }
}
