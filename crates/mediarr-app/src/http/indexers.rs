//! The administrator's indexers and the search of them (ADR-018). A key is accepted and
//! never given back.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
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
    indexers::{Error, Indexers},
    outbound::{self, MAX_QUERY},
    signin::SignIn,
    torznab::ParseError,
};

/// The routes need the sign-in as state, and share one list.
pub(super) fn routes(indexers: Arc<Indexers>) -> Router<Arc<SignIn>> {
    let shared = || Arc::clone(&indexers);
    let (seen, added, changed, removed, tested, searched) =
        (shared(), shared(), shared(), shared(), shared(), shared());
    Router::new()
        .route(
            "/api/v1/sources",
            get(move |state, headers| list(state, headers, Arc::clone(&seen)))
                .post(move |state, request| add(state, request, Arc::clone(&added))),
        )
        .route(
            "/api/v1/sources/{id}",
            post(move |state, id, request| change(state, id, request, Arc::clone(&changed)))
                .delete(move |state, headers, id| remove(state, headers, id, Arc::clone(&removed))),
        )
        .route(
            "/api/v1/sources/{id}/test",
            post(move |state, headers, id| test(state, headers, id, Arc::clone(&tested))),
        )
        .route(
            "/api/v1/search",
            post(move |state, request| search(state, request, Arc::clone(&searched))),
        )
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Source {
    id: u32,
    name: String,
    url: String,
    enabled: bool,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Sources {
    indexers: Vec<Source>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewSource {
    name: String,
    /// The indexer's Torznab or Newznab address.
    url: String,
    /// Empty where the indexer needs none.
    api_key: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    enabled: bool,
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
    /// The indexers that gave nothing.
    failed: Vec<Failure>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Failure {
    indexer: String,
    message: String,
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
    #[cfg_attr(test, schema(required = true))]
    age_days: Option<u32>,
}

fn failed(problem: Error) -> Response {
    use outbound::Error as Out;
    let bad = StatusCode::BAD_GATEWAY;
    let (status, code, message) = match problem {
        Error::None => (
            StatusCode::CONFLICT,
            ErrorCode::IndexerNone,
            "Add an indexer first, or switch one on.",
        ),
        Error::NotFound => (
            StatusCode::NOT_FOUND,
            ErrorCode::IndexerNotFound,
            "That indexer is not there or is switched off.",
        ),
        Error::Invalid | Error::Outbound(Out::Address) => (
            StatusCode::BAD_REQUEST,
            ErrorCode::IndexerAddress,
            "Give a name and the indexer's address without anything after a ? mark. Public addresses need https; localhost does not work from a container.",
        ),
        Error::Full => (
            StatusCode::CONFLICT,
            ErrorCode::IndexerAddress,
            "Twenty indexers is the most for now.",
        ),
        Error::Busy | Error::Outbound(Out::Busy) => (
            StatusCode::CONFLICT,
            ErrorCode::SearchBusy,
            "Still working on the last request. Try again in a moment.",
        ),
        Error::NotStored => (
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::IndexerNotStored,
            "The change could not be saved. See Mediarr's log.",
        ),
        Error::Unreadable => (
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::IndexerUnreadable,
            "indexers.json in the configuration folder cannot be used, so it was left as it is. See Mediarr's log, repair or move the file, then restart.",
        ),
        Error::Outbound(Out::Waiting(_)) => (
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::SearchWaiting,
            "The indexer failed a request. Wait, then try again.",
        ),
        Error::Outbound(Out::Resolve | Out::Connect | Out::Tls) => (
            bad,
            ErrorCode::IndexerUnreachable,
            "The indexer could not be reached. Check the address.",
        ),
        Error::Outbound(Out::Refused(_) | Out::Reply(ParseError::Indexer(Some(100..=102)))) => (
            bad,
            ErrorCode::IndexerRefused,
            "The indexer refused the API key.",
        ),
        Error::Outbound(Out::Timeout) => (
            StatusCode::GATEWAY_TIMEOUT,
            ErrorCode::SearchTimedOut,
            "The indexer took too long.",
        ),
        Error::Outbound(_) => (
            bad,
            ErrorCode::IndexerFailed,
            "That did not answer as a Torznab or Newznab indexer does. Check the address.",
        ),
    };
    error(status, code, message).into_response()
}

fn listed(indexers: &Indexers) -> Response {
    let indexers = indexers
        .list()
        .into_iter()
        .map(|found| Source {
            id: found.id,
            name: found.name,
            url: found.url,
            enabled: found.enabled,
        })
        .collect();
    (no_store(), Json(Sources { indexers })).into_response()
}

/// The list after a change, or why there was none.
fn answered(indexers: &Indexers, result: Result<(), Error>) -> Response {
    match result {
        Ok(()) => listed(indexers),
        Err(problem) => failed(problem),
    }
}

/// An id the list could hold. Anything else is one it does not.
fn number(id: &str) -> u32 {
    id.parse().unwrap_or(0)
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/sources",
    security(("session" = [])),
    responses(
        (status = 200, description = "The indexers, never their keys", body = Sources),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 503, description = "Error: indexer_unreadable", body = ErrorEnvelope),
    ),
))]
pub(super) async fn list(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    indexers: Arc<Indexers>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    answered(&indexers, indexers.readable())
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/sources",
    description = "Asks the indexer for its capabilities and adds it if it answers.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = NewSource,
    responses(
        (status = 200, description = "Added", body = Sources),
        (status = 400, description = "Error: invalid_request, indexer_address", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy, indexer_address", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: indexer_unreachable, indexer_refused, indexer_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: indexer_not_stored, indexer_unreadable", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn add(
    State(state): State<Arc<SignIn>>,
    request: Request,
    indexers: Arc<Indexers>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let entered: NewSource = match read(body).await {
        Ok(entered) => entered,
        Err(error) => return error.into_response(),
    };
    let key = Zeroizing::new(entered.api_key);
    // The body may have taken seconds, and the session may have ended meanwhile.
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let added = indexers.add(&entered.name, &entered.url, Some(key)).await;
    answered(&indexers, added)
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/sources/{id}",
    description = "Switches an indexer on or off.",
    security(("session" = [])),
    params(
        ("id" = String, Path, description = "The indexer"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Change,
    responses(
        (status = 200, description = "Changed", body = Sources),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 404, description = "Error: indexer_not_found", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 503, description = "Error: indexer_not_stored, indexer_unreadable", body = ErrorEnvelope),
    ),
))]
pub(super) async fn change(
    State(state): State<Arc<SignIn>>,
    Path(id): Path<String>,
    request: Request,
    indexers: Arc<Indexers>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let Ok(change) = read::<Change>(body).await else {
        return INVALID_REQUEST.into_response();
    };
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let changed = indexers.set_enabled(number(&id), change.enabled).await;
    answered(&indexers, changed)
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/sources/{id}",
    security(("session" = [])),
    params(
        ("id" = String, Path, description = "The indexer"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 200, description = "Removed, with its key", body = Sources),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 404, description = "Error: indexer_not_found", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 503, description = "Error: indexer_not_stored, indexer_unreadable", body = ErrorEnvelope),
    ),
))]
pub(super) async fn remove(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    indexers: Arc<Indexers>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let removed = indexers.remove(number(&id)).await;
    answered(&indexers, removed)
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/sources/{id}/test",
    security(("session" = [])),
    params(
        ("id" = String, Path, description = "The indexer"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 200, description = "It answered", body = Sources),
        (status = 400, description = "Error: indexer_address", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 404, description = "Error: indexer_not_found", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: indexer_unreachable, indexer_refused, indexer_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn test(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    indexers: Arc<Indexers>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let tested = indexers.test(number(&id)).await;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    answered(&indexers, tested)
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/search",
    description = "Asks every indexer that is switched on. Nothing is downloaded or stored.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Query,
    responses(
        (status = 200, description = "What the indexers listed", body = Results),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: indexer_none, search_busy", body = ErrorEnvelope),
        (status = 503, description = "Error: indexer_unreadable", body = ErrorEnvelope),
    ),
))]
pub(super) async fn search(
    State(state): State<Arc<SignIn>>,
    request: Request,
    indexers: Arc<Indexers>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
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
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let found = indexers.search(text).await;
    // Signing out while it ran withholds the answer.
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    match found {
        Ok(found) => {
            let releases = found
                .releases
                .into_iter()
                .map(|release| Release {
                    title: release.title,
                    indexer: release.indexer,
                    size: release.size.map(|size| size.to_string()),
                    seeders: release.seeders,
                    age_days: release.age_days,
                })
                .collect();
            let failed = found
                .failed
                .into_iter()
                .map(|(indexer, error)| Failure {
                    indexer,
                    message: error.to_string(),
                })
                .collect();
            (no_store(), Json(Results { releases, failed })).into_response()
        }
        Err(problem) => failed(problem),
    }
}
