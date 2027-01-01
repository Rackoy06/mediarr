//! The library's routes (ADR-021). They change only what Mediarr has noted.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
use super::ErrorEnvelope;
use super::{
    ApiError, ErrorCode, no_store,
    sign_in::{INVALID_REQUEST, error, read, session},
    titles,
};
use crate::{
    downloads::Downloads,
    library::{self, AddError, Library, State as Standing, Target},
    signin::SignIn,
    tmdb::{Kind, Tmdb},
};

#[derive(Clone)]
pub(super) struct Shelves {
    pub(super) library: Arc<Library>,
    pub(super) tmdb: Arc<Tmdb>,
    pub(super) downloads: Arc<Downloads>,
}

pub(super) fn routes(shelves: Shelves) -> Router<Arc<SignIn>> {
    let shared = || shelves.clone();
    let (listed, added, watched, removed, marked) =
        (shared(), shared(), shared(), shared(), shared());
    Router::new()
        .route(
            "/api/v1/library",
            get(move |state, headers| list(state, headers, listed.clone()))
                .post(move |state, request| add(state, request, added.clone())),
        )
        .route(
            "/api/v1/library/{kind}/{id}",
            post(move |state, ids, request| watch(state, ids, request, watched.clone()))
                .delete(move |state, headers, ids| remove(state, headers, ids, removed.clone())),
        )
        .route(
            "/api/v1/library/{kind}/{id}/have",
            post(move |state, ids, request| have(state, ids, request, marked.clone())),
        )
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Shelf {
    titles: Vec<Shelved>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Shelved {
    /// `movie` or `show`.
    kind: String,
    id: u32,
    title: String,
    #[cfg_attr(test, schema(required = true))]
    year: Option<u16>,
    #[cfg_attr(test, schema(required = true))]
    poster: Option<String>,
    anime: bool,
    monitored: bool,
    /// `have`, `downloaded`, `downloading`, `unknown`, `partial`, `wanted` or `unmonitored`.
    state: &'static str,
    /// Per cent, while downloading.
    #[cfg_attr(test, schema(required = true))]
    progress: Option<u8>,
    units: Vec<Held>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Held {
    /// Neither number for a film; no episode for a whole season.
    #[cfg_attr(test, schema(required = true))]
    season: Option<u32>,
    #[cfg_attr(test, schema(required = true))]
    episode: Option<u32>,
    state: &'static str,
    #[cfg_attr(test, schema(required = true))]
    progress: Option<u8>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    /// `movie` or `show`.
    kind: String,
    /// TMDB's number.
    id: u32,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Watch {
    monitored: bool,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Have {
    /// For a show.
    #[serde(default)]
    season: Option<u32>,
    #[serde(default)]
    episode: Option<u32>,
    have: bool,
}

const fn words(state: Standing) -> (&'static str, Option<u8>) {
    match state {
        Standing::Have => ("have", None),
        Standing::Downloaded => ("downloaded", None),
        Standing::Downloading(done) => ("downloading", Some(done)),
        Standing::Unknown => ("unknown", None),
        Standing::Partial => ("partial", None),
        Standing::Wanted => ("wanted", None),
        Standing::Unmonitored => ("unmonitored", None),
    }
}

pub(super) fn not_stored() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorCode::LibraryNotStored,
        "The library could not be read or changed. See Mediarr's log.",
    )
    .into_response()
}

pub(super) fn not_added(problem: AddError) -> Response {
    match problem {
        AddError::Tmdb(problem) => titles::failed(problem),
        AddError::Full => error(
            StatusCode::CONFLICT,
            ErrorCode::LibraryFull,
            "The library is full.",
        )
        .into_response(),
        AddError::NotStored => not_stored(),
    }
}

/// `movie` or `show`, and TMDB's number.
pub(super) fn named(kind: &str, id: &str) -> Result<(Kind, u32), ApiError> {
    let kind = match kind {
        "movie" => Kind::Movie,
        "show" => Kind::Show,
        _ => return Err(INVALID_REQUEST),
    };
    id.parse().map(|id| (kind, id)).map_err(|_| INVALID_REQUEST)
}

async fn shelf(shelves: &Shelves) -> Response {
    let Some(entries) = shelves.library.list(&shelves.downloads.client).await else {
        return not_stored();
    };
    let titles = entries
        .into_iter()
        .map(|entry| {
            let (state, progress) = words(entry.state);
            Shelved {
                state,
                progress,
                units: entry
                    .units
                    .into_iter()
                    .map(|unit| {
                        let (state, progress) = words(unit.state);
                        Held {
                            season: unit.season,
                            episode: unit.episode,
                            state,
                            progress,
                        }
                    })
                    .collect(),
                kind: entry.row.kind,
                id: entry.row.tmdb_id,
                title: entry.row.title,
                year: entry.row.year,
                poster: entry.row.poster,
                anime: entry.row.anime,
                monitored: entry.row.monitored,
            }
        })
        .collect();
    (no_store(), Json(Shelf { titles })).into_response()
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/library",
    description = "What the owner has and wants. qBittorrent is asked how far along unfinished downloads are.",
    security(("session" = [])),
    responses(
        (status = 200, description = "The library", body = Shelf),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 503, description = "Error: library_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn list(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    shelves: Shelves,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let found = shelf(&shelves).await;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    found
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/library",
    description = "Adds a title. Nothing is searched for or downloaded.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Add,
    responses(
        (status = 200, description = "The library with it", body = Shelf),
        (status = 400, description = "Error: invalid_request, metadata_token", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: library_full, metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: library_not_stored, metadata_not_stored", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn add(
    State(state): State<Arc<SignIn>>,
    request: Request,
    shelves: Shelves,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let chosen: Add = match read(body).await {
        Ok(chosen) => chosen,
        Err(error) => return error.into_response(),
    };
    let (kind, id) = match named(&chosen.kind, &chosen.id.to_string()) {
        Ok(found) => found,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    match shelves.library.ensure(&shelves.tmdb, kind, id).await {
        Ok(()) => shelf(&shelves).await,
        Err(problem) => not_added(problem),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/library/{kind}/{id}",
    security(("session" = [])),
    params(
        ("kind" = String, Path, description = "`movie` or `show`"),
        ("id" = String, Path, description = "TMDB's number"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Watch,
    responses(
        (status = 200, description = "The library after the change", body = Shelf),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 503, description = "Error: library_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn watch(
    State(state): State<Arc<SignIn>>,
    Path((kind, id)): Path<(String, String)>,
    request: Request,
    shelves: Shelves,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let chosen: Watch = match read(body).await {
        Ok(chosen) => chosen,
        Err(error) => return error.into_response(),
    };
    let (kind, id) = match named(&kind, &id) {
        Ok(found) => found,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let done = shelves
        .library
        .with(move |store| store.set_monitored(library::name(kind), id, chosen.monitored))
        .await;
    match done {
        Some(()) => shelf(&shelves).await,
        None => not_stored(),
    }
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/library/{kind}/{id}",
    description = "Forgets a title. No file or torrent is touched.",
    security(("session" = [])),
    params(
        ("kind" = String, Path, description = "`movie` or `show`"),
        ("id" = String, Path, description = "TMDB's number"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 200, description = "The library without it", body = Shelf),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 503, description = "Error: library_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn remove(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
    shelves: Shelves,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let (kind, id) = match named(&kind, &id) {
        Ok(found) => found,
        Err(error) => return error.into_response(),
    };
    let done = shelves
        .library
        .with(move |store| store.remove_title(library::name(kind), id))
        .await;
    match done {
        Some(()) => shelf(&shelves).await,
        None => not_stored(),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/library/{kind}/{id}/have",
    description = "Notes that the owner already has a film, season or episode, or no longer says so.",
    security(("session" = [])),
    params(
        ("kind" = String, Path, description = "`movie` or `show`"),
        ("id" = String, Path, description = "TMDB's number"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Have,
    responses(
        (status = 200, description = "The library after the change", body = Shelf),
        (status = 400, description = "Error: invalid_request, metadata_token", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: library_full, metadata_not_set, search_busy", body = ErrorEnvelope),
        (status = 429, description = "Error: search_waiting", body = ErrorEnvelope),
        (status = 502, description = "Error: metadata_unreachable, metadata_refused, metadata_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: library_not_stored, metadata_not_stored", body = ErrorEnvelope),
        (status = 504, description = "Error: search_timed_out", body = ErrorEnvelope),
    ),
))]
pub(super) async fn have(
    State(state): State<Arc<SignIn>>,
    Path((kind, id)): Path<(String, String)>,
    request: Request,
    shelves: Shelves,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let chosen: Have = match read(body).await {
        Ok(chosen) => chosen,
        Err(error) => return error.into_response(),
    };
    let target = match named(&kind, &id) {
        Ok((kind, tmdb_id)) => Target {
            kind,
            tmdb_id,
            season: chosen.season,
            episode: chosen.episode,
        },
        Err(error) => return error.into_response(),
    };
    if !target.sound() {
        return INVALID_REQUEST.into_response();
    }
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    if let Err(problem) = shelves
        .library
        .ensure(&shelves.tmdb, target.kind, target.tmdb_id)
        .await
    {
        return not_added(problem);
    }
    let done = shelves
        .library
        .with(move |store| store.set_have(target.key(), chosen.have))
        .await;
    match done {
        Some(()) => shelf(&shelves).await,
        None => not_stored(),
    }
}
