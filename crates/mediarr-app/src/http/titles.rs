//! Looking up films and shows (ADR-019). The TMDB token is accepted and never given
//! back, and posters pass through here so that a browser asks nobody else.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[cfg(test)]
use super::ErrorEnvelope;
use super::{
    ApiError, ErrorCode, no_store,
    sign_in::{INVALID_REQUEST, error, read, session},
};
use crate::{
    outbound::{self, MAX_QUERY},
    signin::SignIn,
    tmdb::{self, Error, Kind, Tmdb},
};

pub(super) fn routes(tmdb: Arc<Tmdb>) -> Router<Arc<SignIn>> {
    let shared = || Arc::clone(&tmdb);
    let (seen, saved, removed) = (shared(), shared(), shared());
    let (searched, shown, listed, pictured) = (shared(), shared(), shared(), shared());
    let popular = shared();
    let (described, widened) = (shared(), shared());
    Router::new()
        .route(
            "/api/v1/metadata",
            get(move |state, headers| connection(state, headers, Arc::clone(&seen)))
                .post(move |state, request| connect(state, request, Arc::clone(&saved)))
                .delete(move |state, headers| forget(state, headers, Arc::clone(&removed))),
        )
        .route(
            "/api/v1/titles",
            post(move |state, request| search(state, request, Arc::clone(&searched))),
        )
        .route(
            "/api/v1/titles/trending",
            get(move |state, headers| trending(state, headers, Arc::clone(&popular))),
        )
        .route(
            "/api/v1/titles/show/{id}",
            get(move |state, headers, id| seasons(state, headers, id, Arc::clone(&shown))),
        )
        .route(
            "/api/v1/titles/show/{id}/season/{number}",
            get(move |state, headers, ids| episodes(state, headers, ids, Arc::clone(&listed))),
        )
        .route(
            "/api/v1/details/{kind}/{id}",
            get(move |state, headers, ids| details(state, headers, ids, Arc::clone(&described))),
        )
        .route(
            "/api/v1/backdrops/{file}",
            get(move |state, headers, file| backdrop(state, headers, file, Arc::clone(&widened))),
        )
        .route(
            "/api/v1/posters/{file}",
            get(move |state, headers, file| poster(state, headers, file, Arc::clone(&pictured))),
        )
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Metadata {
    /// Whether a TMDB token is saved.
    configured: bool,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Token {
    /// TMDB's "API Read Access Token".
    token: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TitleQuery {
    /// 1 to 256 bytes once surrounding spaces are removed, without control characters.
    query: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Titles {
    titles: Vec<Title>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Title {
    /// `movie` or `show`.
    kind: &'static str,
    id: u32,
    title: String,
    #[cfg_attr(test, schema(required = true))]
    year: Option<u16>,
    overview: String,
    /// For `/api/v1/posters/{file}`.
    #[cfg_attr(test, schema(required = true))]
    poster: Option<String>,
    anime: bool,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Seasons {
    seasons: Vec<Season>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Season {
    number: u32,
    name: String,
    episodes: u32,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Episodes {
    episodes: Vec<Episode>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Episode {
    number: u32,
    name: String,
    #[cfg_attr(test, schema(required = true))]
    aired: Option<String>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Details {
    title: Title,
    tagline: String,
    /// TMDB users' average out of 100.
    #[cfg_attr(test, schema(required = true))]
    score: Option<u8>,
    votes: u32,
    /// Minutes, for a film.
    #[cfg_attr(test, schema(required = true))]
    runtime: Option<u32>,
    genres: Vec<String>,
    /// The directors of a film, or the creators of a show.
    makers: Vec<String>,
    /// For `/api/v1/backdrops/{file}`.
    #[cfg_attr(test, schema(required = true))]
    backdrop: Option<String>,
    cast: Vec<Person>,
    /// What TMDB recommends to whoever liked this.
    similar: Vec<Title>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Person {
    name: String,
    role: String,
    /// For `/api/v1/posters/{file}`.
    #[cfg_attr(test, schema(required = true))]
    photo: Option<String>,
}

pub(super) fn failed(problem: Error) -> Response {
    use outbound::Error as Out;
    let bad = StatusCode::BAD_GATEWAY;
    let (status, code, message) = match problem {
        Error::NotSet => (
            StatusCode::CONFLICT,
            ErrorCode::MetadataNotSet,
            "Add your TMDB token in Settings first.",
        ),
        Error::Token => (
            StatusCode::BAD_REQUEST,
            ErrorCode::MetadataToken,
            "Copy TMDB's \"API Read Access Token\", the long one.",
        ),
        Error::Busy | Error::Outbound(Out::Busy) => (
            StatusCode::CONFLICT,
            ErrorCode::SearchBusy,
            "Still working on the last request. Try again in a moment.",
        ),
        Error::NotStored => (
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::MetadataNotStored,
            "The token could not be saved. See Mediarr's log.",
        ),
        Error::Outbound(Out::Waiting(_) | Out::Limited) => (
            StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::SearchWaiting,
            "TMDB failed a request or asked for fewer. Wait, then try again.",
        ),
        Error::Outbound(Out::Resolve | Out::Address | Out::Connect | Out::Tls) => (
            bad,
            ErrorCode::MetadataUnreachable,
            "TMDB could not be reached. Check that Mediarr has internet access.",
        ),
        Error::Outbound(Out::Refused(_)) => (
            bad,
            ErrorCode::MetadataRefused,
            "TMDB refused the token. Copy the \"API Read Access Token\" again.",
        ),
        Error::Outbound(Out::Timeout) => (
            StatusCode::GATEWAY_TIMEOUT,
            ErrorCode::SearchTimedOut,
            "TMDB took too long.",
        ),
        Error::Outbound(_) => (
            bad,
            ErrorCode::MetadataFailed,
            "TMDB did not answer as expected. Try again.",
        ),
    };
    error(status, code, message).into_response()
}

/// A positive number, or a refusal.
fn number(text: &str) -> Result<u32, ApiError> {
    text.parse().map_err(|_| INVALID_REQUEST)
}

fn configured(tmdb: &Tmdb) -> Response {
    let metadata = Metadata {
        configured: tmdb.configured(),
    };
    (no_store(), Json(metadata)).into_response()
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/metadata",
    security(("session" = [])),
    responses(
        (status = 200, description = "Whether TMDB is set up", body = Metadata),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
pub(super) async fn connection(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    tmdb: Arc<Tmdb>,
) -> Response {
    match session(&state, &headers) {
        Ok(_) => configured(&tmdb),
        Err(error) => error.into_response(),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/metadata",
    description = "Saves the token if TMDB accepts it.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Token,
    responses(
        (status = 200, description = "Saved", body = Metadata),
        (status = 400, description = "Error: invalid_request, metadata_token", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: metadata_not_stored", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn connect(
    State(state): State<Arc<SignIn>>,
    request: Request,
    tmdb: Arc<Tmdb>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let entered: Token = match read(body).await {
        Ok(entered) => entered,
        Err(error) => return error.into_response(),
    };
    let token = Zeroizing::new(entered.token);
    // The body may have taken seconds, and the session may have ended meanwhile.
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    match tmdb.connect(token).await {
        Ok(()) => configured(&tmdb),
        Err(problem) => failed(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/metadata",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 200, description = "The token is removed", body = Metadata),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 503, description = "Error: metadata_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn forget(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    tmdb: Arc<Tmdb>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match tmdb.forget().await {
        Ok(()) => configured(&tmdb),
        Err(problem) => failed(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/titles",
    description = "Films and shows of a name, anime among them.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = TitleQuery,
    responses(
        (status = 200, description = "What TMDB lists", body = Titles),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn search(
    State(state): State<Arc<SignIn>>,
    request: Request,
    tmdb: Arc<Tmdb>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let asked: TitleQuery = match read(body).await {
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
    let found = tmdb.search(text).await;
    // Signing out while it ran withholds the answer.
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    titles(found)
}

fn shown_as(title: tmdb::Title) -> Title {
    Title {
        kind: match title.kind {
            Kind::Movie => "movie",
            Kind::Show => "show",
        },
        id: title.id,
        title: title.title,
        year: title.year,
        overview: title.overview,
        poster: title.poster,
        anime: title.anime,
    }
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/details/{kind}/{id}",
    description = "One film or show, with its cast and what TMDB recommends beside it.",
    security(("session" = [])),
    params(
        ("kind" = String, Path, description = "`movie` or `show`"),
        ("id" = String, Path, description = "TMDB's number for it")
    ),
    responses(
        (status = 200, description = "What TMDB says of it", body = Details),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn details(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    tmdb: Arc<Tmdb>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let kind = match kind.as_str() {
        "movie" => Kind::Movie,
        "show" => Kind::Show,
        _ => return INVALID_REQUEST.into_response(),
    };
    let id = match number(&id) {
        Ok(id) => id,
        Err(error) => return error.into_response(),
    };
    let found = tmdb.details(kind, id).await;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match found {
        Ok(found) => {
            let details = Details {
                title: shown_as(found.title),
                tagline: found.tagline,
                score: found.score,
                votes: found.votes,
                runtime: found.runtime,
                genres: found.genres,
                makers: found.makers,
                backdrop: found.backdrop,
                cast: found
                    .cast
                    .into_iter()
                    .map(|person| Person {
                        name: person.name,
                        role: person.role,
                        photo: person.photo,
                    })
                    .collect(),
                similar: found.similar.into_iter().map(shown_as).collect(),
            };
            (no_store(), Json(details)).into_response()
        }
        Err(problem) => failed(problem),
    }
}

fn titles(found: Result<Vec<tmdb::Title>, Error>) -> Response {
    match found {
        Ok(found) => {
            let titles = found.into_iter().map(shown_as).collect();
            (no_store(), Json(Titles { titles })).into_response()
        }
        Err(problem) => failed(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/titles/trending",
    description = "What TMDB lists as trending this week.",
    security(("session" = [])),
    responses(
        (status = 200, description = "What TMDB lists", body = Titles),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn trending(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    tmdb: Arc<Tmdb>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let found = tmdb.trending().await;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    titles(found)
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/titles/show/{id}",
    security(("session" = [])),
    params(("id" = String, Path, description = "TMDB's number for the show")),
    responses(
        (status = 200, description = "Its seasons", body = Seasons),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn seasons(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    tmdb: Arc<Tmdb>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let id = match number(&id) {
        Ok(id) => id,
        Err(error) => return error.into_response(),
    };
    let found = tmdb.seasons(id).await;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match found {
        Ok(found) => {
            let seasons = found
                .into_iter()
                .map(|season| Season {
                    number: season.number,
                    name: season.name,
                    episodes: season.episodes,
                })
                .collect();
            (no_store(), Json(Seasons { seasons })).into_response()
        }
        Err(problem) => failed(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/titles/show/{id}/season/{number}",
    security(("session" = [])),
    params(
        ("id" = String, Path, description = "TMDB's number for the show"),
        ("number" = String, Path, description = "The season")
    ),
    responses(
        (status = 200, description = "Its episodes", body = Episodes),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn episodes(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path((id, season)): Path<(String, String)>,
    tmdb: Arc<Tmdb>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let (id, season) = match (number(&id), number(&season)) {
        (Ok(id), Ok(season)) => (id, season),
        (Err(error), _) | (_, Err(error)) => return error.into_response(),
    };
    let found = tmdb.episodes(id, season).await;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match found {
        Ok(found) => {
            let episodes = found
                .into_iter()
                .map(|episode| Episode {
                    number: episode.number,
                    name: episode.name,
                    aired: episode.aired,
                })
                .collect();
            (no_store(), Json(Episodes { episodes })).into_response()
        }
        Err(problem) => failed(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/posters/{file}",
    description = "A poster, fetched from TMDB. A browser may keep it for a day.",
    security(("session" = [])),
    params(("file" = String, Path, description = "As a search named it")),
    responses(
        (status = 200, description = "A JPEG or PNG"),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn poster(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path(file): Path<String>,
    tmdb: Arc<Tmdb>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    picture(tmdb.poster(&file).await)
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/backdrops/{file}",
    description = "The wide picture behind a title, fetched from TMDB.",
    security(("session" = [])),
    params(("file" = String, Path, description = "As a title's details named it")),
    responses(
        (status = 200, description = "A JPEG or PNG"),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn backdrop(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path(file): Path<String>,
    tmdb: Arc<Tmdb>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    picture(tmdb.backdrop(&file).await)
}

fn picture(found: Result<tmdb::Poster, Error>) -> Response {
    match found {
        Ok(found) => {
            let headers = [
                (header::CONTENT_TYPE, found.kind),
                (header::CACHE_CONTROL, "private, max-age=86400"),
            ];
            (headers, found.bytes).into_response()
        }
        Err(problem) => failed(problem),
    }
}
