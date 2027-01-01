//! The download client and the sending of a chosen release to it (ADR-020). Its password
//! is accepted and never given back, and a release is named only by the id a search gave.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[cfg(test)]
use super::ErrorEnvelope;
use super::library::Shelves;
use super::{
    ErrorCode, no_store,
    sign_in::{INVALID_REQUEST, error, read, session},
};
use crate::{
    downloads::{Downloads, Error, Outcome},
    library::Target,
    outbound,
    qbittorrent::{self, Categories, Sort},
    signin::SignIn,
    tmdb::Kind,
    torrent,
};

pub(super) fn routes(downloads: Arc<Downloads>, shelves: Option<Shelves>) -> Router<Arc<SignIn>> {
    let shared = || Arc::clone(&downloads);
    let (seen, saved, removed, grabbed) = (shared(), shared(), shared(), shared());
    let sorted = shared();
    Router::new()
        .route(
            "/api/v1/downloader",
            get(move |state, headers| connection(state, headers, Arc::clone(&seen)))
                .post(move |state, request| connect(state, request, Arc::clone(&saved)))
                .delete(move |state, headers| forget(state, headers, Arc::clone(&removed))),
        )
        .route(
            "/api/v1/downloader/categories",
            post(move |state, request| recategorise(state, request, Arc::clone(&sorted))),
        )
        .route(
            "/api/v1/downloads",
            post(move |state, request| grab(state, request, Arc::clone(&grabbed), shelves.clone())),
        )
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Downloader {
    /// Where qBittorrent is, or nothing before it is connected.
    #[cfg_attr(test, schema(required = true))]
    url: Option<String>,
    /// Empty for qBittorrent's own default, as are the other two.
    films: String,
    shows: String,
    anime: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectDownloader {
    /// Such as `http://qbittorrent:8080`.
    url: String,
    username: String,
    password: String,
    /// A category that already exists in qBittorrent, or empty, as are the other two.
    films: String,
    shows: String,
    anime: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recategorise {
    films: String,
    shows: String,
    anime: String,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grab {
    /// As a search gave it.
    id: String,
    /// `movie`, `show` or `anime`, where the reader chose a title. Otherwise the release's
    /// own categories decide.
    #[serde(default)]
    kind: Option<String>,
    /// The title and part of it being downloaded, to be noted in the library.
    #[serde(default)]
    target: Option<Wanted>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    /// `movie` or `show`.
    kind: String,
    id: u32,
    /// For a show; no episode means the whole season.
    #[serde(default)]
    season: Option<u32>,
    #[serde(default)]
    episode: Option<u32>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct Grabbed {
    /// `added` or `already`.
    outcome: &'static str,
}

fn failed(problem: Error) -> Response {
    use crate::prowlarr::Error as Indexers;
    use outbound::Error as Out;
    use qbittorrent::Error as Client;
    let bad = StatusCode::BAD_GATEWAY;
    let conflict = StatusCode::CONFLICT;
    let (status, code, message) = match problem {
        Error::Claimed => (
            conflict,
            ErrorCode::DownloadClaimed,
            "Another release of this is already in qBittorrent. Remove it there first.",
        ),
        Error::Elsewhere => (
            conflict,
            ErrorCode::DownloadClaimed,
            "Another release of this was sent to a qBittorrent at a different address, so Mediarr cannot check it. Add this one in qBittorrent directly.",
        ),
        Error::Gone | Error::Withdrawn => (
            conflict,
            ErrorCode::DownloadGone,
            "That result is no longer offered. Search again.",
        ),
        Error::NotStored | Error::Client(Client::NotStored) => (
            StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::DownloaderNotStored,
            "It could not be written down, so nothing was done. See Mediarr's log.",
        ),
        Error::Rejected => (
            bad,
            ErrorCode::DownloadRefused,
            "qBittorrent would not take it.",
        ),
        Error::Unknown => (
            bad,
            ErrorCode::DownloadUnknown,
            "It was sent, but qBittorrent does not list it. Mediarr will not send it again; look in qBittorrent, and add it there if it never appears.",
        ),
        Error::Torrent(torrent::Error::Unsupported) => (
            bad,
            ErrorCode::DownloadUnsupported,
            "Mediarr does not hand on this kind of torrent. Choose another release.",
        ),
        Error::Torrent(torrent::Error::Invalid) | Error::Prowlarr(Indexers::Outbound(_)) => (
            bad,
            ErrorCode::DownloadFailed,
            "Prowlarr did not give a usable torrent for it. Choose another release.",
        ),
        Error::Prowlarr(_) => (
            conflict,
            ErrorCode::ProwlarrNotSet,
            "Connect Prowlarr first.",
        ),
        Error::Client(Client::NotSet) => (
            conflict,
            ErrorCode::DownloaderNotSet,
            "Connect qBittorrent first.",
        ),
        Error::Client(Client::Invalid | Client::Outbound(Out::Address)) => (
            StatusCode::BAD_REQUEST,
            ErrorCode::DownloaderAddress,
            "Use qBittorrent's address on your network, such as http://192.168.1.10:8080, with its user name and password. localhost does not work from a container.",
        ),
        Error::Client(Client::Busy | Client::Outbound(Out::Busy)) => (
            conflict,
            ErrorCode::SearchBusy,
            "Still working on the last request. Try again in a moment.",
        ),
        Error::Client(Client::Refused) => (
            bad,
            ErrorCode::DownloaderRefused,
            "qBittorrent refused the user name or password.",
        ),
        Error::Client(Client::NoCategory) => (
            StatusCode::BAD_REQUEST,
            ErrorCode::DownloaderCategory,
            "qBittorrent has no category of that name. Make it there first, or leave it empty.",
        ),
        Error::Client(Client::Outbound(Out::Resolve | Out::Connect | Out::Tls)) => (
            bad,
            ErrorCode::DownloaderUnreachable,
            "qBittorrent could not be reached. Check the address.",
        ),
        Error::Client(Client::Failed | Client::Outbound(_)) => (
            bad,
            ErrorCode::DownloaderFailed,
            "That did not answer as qBittorrent does. Check the address.",
        ),
    };
    error(status, code, message).into_response()
}

fn connected(downloads: &Downloads) -> Response {
    let current = downloads.client.current();
    let url = current.as_ref().map(|found| found.url.clone());
    let categories = current
        .map(|found| found.categories.clone())
        .unwrap_or_default();
    let downloader = Downloader {
        url,
        films: categories.films,
        shows: categories.shows,
        anime: categories.anime,
    };
    (no_store(), Json(downloader)).into_response()
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/downloader",
    security(("session" = [])),
    responses(
        (status = 200, description = "The qBittorrent connection, without its sign-in", body = Downloader),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
    ),
))]
pub(super) async fn connection(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    downloads: Arc<Downloads>,
) -> Response {
    match session(&state, &headers) {
        Ok(_) => connected(&downloads),
        Err(error) => error.into_response(),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/downloader",
    description = "Signs in to qBittorrent and saves the connection if that works.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = ConnectDownloader,
    responses(
        (status = 200, description = "Saved", body = Downloader),
        (status = 400, description = "Error: invalid_request, downloader_address, downloader_category", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 502, description = "Error: downloader_unreachable, downloader_refused, downloader_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: downloader_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn connect(
    State(state): State<Arc<SignIn>>,
    request: Request,
    downloads: Arc<Downloads>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let entered: ConnectDownloader = match read(body).await {
        Ok(entered) => entered,
        Err(error) => return error.into_response(),
    };
    let password = Zeroizing::new(entered.password);
    // The body may have taken seconds, and the session may have ended meanwhile.
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let categories = Categories {
        films: entered.films,
        shows: entered.shows,
        anime: entered.anime,
    };
    let saved = downloads
        .client
        .connect(&entered.url, &entered.username, password, &categories)
        .await;
    match saved {
        Ok(()) => connected(&downloads),
        Err(problem) => failed(Error::Client(problem)),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/downloader/categories",
    description = "Changes the categories of the saved connection.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Recategorise,
    responses(
        (status = 200, description = "Saved", body = Downloader),
        (status = 400, description = "Error: invalid_request, downloader_category", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: downloader_not_set, search_busy", body = ErrorEnvelope),
        (status = 502, description = "Error: downloader_unreachable, downloader_refused, downloader_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: downloader_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn recategorise(
    State(state): State<Arc<SignIn>>,
    request: Request,
    downloads: Arc<Downloads>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let entered: Recategorise = match read(body).await {
        Ok(entered) => entered,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let categories = Categories {
        films: entered.films,
        shows: entered.shows,
        anime: entered.anime,
    };
    match downloads.client.recategorise(&categories).await {
        Ok(()) => connected(&downloads),
        Err(problem) => failed(Error::Client(problem)),
    }
}

#[cfg_attr(test, utoipa::path(
    delete, path = "/api/v1/downloader",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    responses(
        (status = 200, description = "The connection is removed", body = Downloader),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 409, description = "Error: search_busy", body = ErrorEnvelope),
        (status = 503, description = "Error: downloader_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn forget(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    downloads: Arc<Downloads>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    match downloads.client.forget().await {
        Ok(()) => connected(&downloads),
        Err(problem) => failed(Error::Client(problem)),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/downloads",
    description = "Sends one release of this session's search to qBittorrent.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = Grab,
    responses(
        (status = 200, description = "qBittorrent lists it", body = Grabbed),
        (status = 400, description = "Error: invalid_request, downloader_address", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 409, description = "Error: download_claimed, download_gone, downloader_not_set, prowlarr_not_set, search_busy", body = ErrorEnvelope),
        (status = 502, description = "Error: download_refused, download_unknown, download_unsupported, download_failed, downloader_unreachable, downloader_refused, downloader_failed", body = ErrorEnvelope),
        (status = 503, description = "Error: downloader_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn grab(
    State(state): State<Arc<SignIn>>,
    request: Request,
    downloads: Arc<Downloads>,
    shelves: Option<Shelves>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let chosen: Grab = match read(body).await {
        Ok(chosen) => chosen,
        Err(error) => return error.into_response(),
    };
    let token = match session(&state, &parts.headers) {
        Ok(token) => token,
        Err(error) => return error.into_response(),
    };
    let sort = match chosen.kind.as_deref() {
        None => None,
        Some("movie") => Some(Sort::Film),
        Some("show") => Some(Sort::Show),
        Some("anime") => Some(Sort::Anime),
        Some(_) => return INVALID_REQUEST.into_response(),
    };
    let target = match &chosen.target {
        None => None,
        Some(wanted) => {
            let kind = match wanted.kind.as_str() {
                "movie" => Kind::Movie,
                "show" => Kind::Show,
                _ => return INVALID_REQUEST.into_response(),
            };
            let target = Target {
                kind,
                tmdb_id: wanted.id,
                season: wanted.season,
                episode: wanted.episode,
            };
            if !target.sound() {
                return INVALID_REQUEST.into_response();
            }
            Some(target)
        }
    };
    // Into the library first, so that what is sent has somewhere to be noted. A title that
    // cannot be looked up is still downloaded, only not noted.
    let mut noted = None;
    if let (Some(shelves), Some(target)) = (&shelves, target) {
        match shelves
            .library
            .ensure(&shelves.tmdb, target.kind, target.tmdb_id)
            .await
        {
            Ok(()) => noted = Some(target),
            Err(problem) => tracing::warn!(?problem, "the download is not noted in the library"),
        }
    }
    match downloads.grab(token, &chosen.id, sort, noted).await {
        Ok(outcome) => {
            let outcome = match outcome {
                Outcome::Added => "added",
                Outcome::AlreadyThere => "already",
            };
            (no_store(), Json(Grabbed { outcome })).into_response()
        }
        Err(problem) => failed(problem),
    }
}
