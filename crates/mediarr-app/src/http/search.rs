//! Manual search of the development test server (ADR-014). The route exists only when
//! that server was asked for at start and the `indexers` module is enabled. The browser
//! chooses the search text and nothing else.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
use super::ErrorEnvelope;
use super::{
    ApiError, ErrorCode, no_store,
    sign_in::{INVALID_REQUEST, error, read, session},
};
use crate::{
    outbound::{self, Fixture, MAX_QUERY},
    signin::SignIn,
    torznab::Results,
};

const BUSY: ApiError = error(
    StatusCode::CONFLICT,
    ErrorCode::SearchBusy,
    "A search has not ended yet.",
);
const WAITING: ApiError = error(
    StatusCode::TOO_MANY_REQUESTS,
    ErrorCode::SearchWaiting,
    "The test server failed a search. Wait, then try again.",
);
const UNREACHABLE: ApiError = error(
    StatusCode::BAD_GATEWAY,
    ErrorCode::SearchUnreachable,
    "The test server could not be reached.",
);
const TIMED_OUT: ApiError = error(
    StatusCode::GATEWAY_TIMEOUT,
    ErrorCode::SearchTimedOut,
    "The test server took too long.",
);
const FAILED: ApiError = error(
    StatusCode::BAD_GATEWAY,
    ErrorCode::SearchFailed,
    "The test server's reply was an error or could not be used.",
);

pub(super) fn routes(fixture: Arc<Fixture>) -> Router<Arc<SignIn>> {
    Router::new().route(
        "/api/v1/indexers/search",
        post(move |state, request| search(state, request, Arc::clone(&fixture))),
    )
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchRequest {
    /// 1 to 256 bytes once surrounding spaces are removed, without control characters.
    query: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Found {
    releases: Vec<FoundRelease>,
    /// Entries left out for having nothing that may be shown.
    unusable: usize,
    /// Whether the reply held more entries than are read.
    truncated: bool,
}

/// No link, address or identifier: there is nothing here to follow or download.
#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct FoundRelease {
    title: String,
    /// Seconds since 1970, UTC.
    #[cfg_attr(test, schema(required = true))]
    published: Option<i64>,
    /// Bytes, as text, because it need not fit exactly in a JavaScript number.
    #[cfg_attr(test, schema(required = true))]
    size: Option<String>,
    #[cfg_attr(test, schema(required = true))]
    seeders: Option<u32>,
}

impl From<Results> for Found {
    fn from(found: Results) -> Self {
        Self {
            releases: found
                .releases
                .into_iter()
                .map(|release| FoundRelease {
                    title: release.title,
                    published: release.published,
                    size: release.size.map(|size| size.to_string()),
                    seeders: release.seeders,
                })
                .collect(),
            unusable: found.unusable,
            truncated: found.truncated,
        }
    }
}

fn accepted(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty() && text.len() <= MAX_QUERY && !text.chars().any(char::is_control))
        .then_some(text)
}

fn failed(problem: outbound::Error) -> Response {
    use outbound::Error;
    match problem {
        Error::Busy => BUSY.into_response(),
        Error::Waiting(seconds) => {
            let mut response = WAITING.into_response();
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, seconds.into());
            response
        }
        Error::Connect | Error::Resolve | Error::Address => UNREACHABLE.into_response(),
        Error::Timeout => TIMED_OUT.into_response(),
        _ => FAILED.into_response(),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/indexers/search",
    description = "Development test server only; absent unless it is switched on. Stores nothing.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = SearchRequest,
    responses(
        (status = 200, description = "What the test server listed", body = Found),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: search_unreachable, search_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn search(
    State(state): State<Arc<SignIn>>,
    request: Request,
    fixture: Arc<Fixture>,
) -> Response {
    let (parts, body) = request.into_parts();
    let headers: HeaderMap = parts.headers;
    // Before the body is read or anything is asked.
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let asked: SearchRequest = match read(body).await {
        Ok(asked) => asked,
        Err(error) => return error.into_response(),
    };
    let Some(text) = accepted(&asked.query) else {
        return INVALID_REQUEST.into_response();
    };
    // The body may have taken seconds, and the session may have ended meanwhile.
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    // A caller that leaves drops this, which closes the connection to the test server.
    let found = fixture.search(text).await;
    // Signing out while it ran withholds the answer.
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match found {
        Ok(found) => (no_store(), Json(Found::from(found))).into_response(),
        Err(problem) => failed(problem),
    }
}
