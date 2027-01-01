//! The settings of automatic downloading (ADR-022).

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::HeaderMap,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
use super::ErrorEnvelope;
use super::{
    library, no_store,
    sign_in::{INVALID_REQUEST, read, session},
    titles,
};
use crate::{
    auto::{self, Auto, DAILY_CAP},
    library::{self as shelf, AddError},
    qbittorrent::Categories,
    signin::SignIn,
    storage::{AutoState, AutoTitle},
    tmdb::Kind,
};

const PAUSED: &str = "Mediarr has restarted since this was switched on, as after an update or a restored backup. Look in qBittorrent, then switch it on again.";
const RESOLUTIONS: [u16; 4] = [2160, 1080, 720, 480];

pub(super) fn routes(auto: Arc<Auto>) -> Router<Arc<SignIn>> {
    let shared = || Arc::clone(&auto);
    let (shown, saved, switched) = (shared(), shared(), shared());
    Router::new()
        .route(
            "/api/v1/auto",
            get(move |state, headers| settings(state, headers, shown.clone()))
                .post(move |state, request| choose(state, request, saved.clone())),
        )
        .route(
            "/api/v1/library/{kind}/{id}/auto",
            post(move |state, ids, request| switch(state, ids, request, switched.clone())),
        )
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct AutoView {
    /// The switch over every title. A restart turns it off.
    enabled: bool,
    /// Why it is off although it was left on, or empty.
    paused: String,
    /// Picture heights that will do.
    resolutions: Vec<u16>,
    film_gib: u32,
    episode_gib: u32,
    min_seeds: u32,
    /// The most in any 24 hours, and how many of the last 24 hours' are used.
    daily_cap: u32,
    sent_today: u32,
    /// The qBittorrent they go to, and its categories.
    #[cfg_attr(test, schema(required = true))]
    client: Option<String>,
    films_category: String,
    shows_category: String,
    anime_category: String,
    titles: Vec<AutoSwitched>,
    /// What has been, or may have been, sent for without being asked.
    sent: Vec<AutoSent>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct AutoSwitched {
    /// `movie` or `show`.
    kind: String,
    id: u32,
    /// Episodes that aired on or after this day are taken.
    since: String,
    /// A film's release date; without one it is never taken.
    #[cfg_attr(test, schema(required = true))]
    released: Option<String>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Serialize)]
struct AutoSent {
    kind: String,
    id: u32,
    #[cfg_attr(test, schema(required = true))]
    season: Option<u32>,
    #[cfg_attr(test, schema(required = true))]
    episode: Option<u32>,
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoChoice {
    enabled: bool,
    resolutions: Vec<u16>,
    film_gib: u32,
    episode_gib: u32,
    min_seeds: u32,
}

impl AutoChoice {
    fn state(mut self) -> Option<AutoState> {
        self.resolutions.sort_unstable_by(|a, b| b.cmp(a));
        self.resolutions.dedup();
        let sound = !self.resolutions.is_empty()
            && self
                .resolutions
                .iter()
                .all(|height| RESOLUTIONS.contains(height))
            && (1..=200).contains(&self.film_gib)
            && (1..=50).contains(&self.episode_gib)
            && (1..=1000).contains(&self.min_seeds);
        sound.then(|| AutoState {
            enabled: self.enabled,
            resolutions: self
                .resolutions
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(","),
            film_gib: self.film_gib,
            episode_gib: self.episode_gib,
            min_seeds: self.min_seeds,
        })
    }
}

#[cfg_attr(test, derive(utoipa::ToSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoWish {
    auto: bool,
}

async fn view(auto: &Auto) -> Response {
    let since = auto::now() - 24 * 60 * 60;
    let found = auto
        .library
        .with(|store| {
            Ok((
                store.auto_state()?,
                store.auto_titles()?,
                store.auto_grabbed()?,
            ))
        })
        .await;
    let Some((state, titles, grabbed)) = found else {
        return library::not_stored();
    };
    let client = auto.downloads.client.current();
    let categories = client
        .as_ref()
        .map_or_else(Categories::default, |client| client.categories.clone());
    let armed = auto.armed();
    let view = AutoView {
        enabled: state.enabled && armed,
        paused: if state.enabled && !armed {
            PAUSED.to_owned()
        } else {
            String::new()
        },
        resolutions: state
            .resolutions
            .split(',')
            .filter_map(|height| height.parse().ok())
            .collect(),
        film_gib: state.film_gib,
        episode_gib: state.episode_gib,
        min_seeds: state.min_seeds,
        daily_cap: DAILY_CAP,
        sent_today: grabbed.iter().filter(|one| one.at > since).count() as u32,
        client: client.as_ref().map(|client| client.url.clone()),
        films_category: categories.films,
        shows_category: categories.shows,
        anime_category: categories.anime,
        titles: titles
            .into_iter()
            .map(|title| AutoSwitched {
                kind: title.kind,
                id: title.tmdb_id,
                since: title.since,
                released: title.released,
            })
            .collect(),
        sent: grabbed
            .into_iter()
            .map(|one| AutoSent {
                kind: one.kind,
                id: one.tmdb_id,
                season: u32::try_from(one.season).ok(),
                episode: u32::try_from(one.episode).ok(),
            })
            .collect(),
    };
    (no_store(), Json(view)).into_response()
}

#[cfg_attr(test, utoipa::path(
    get, path = "/api/v1/auto",
    description = "How automatic downloading is set up, and what it has sent.",
    security(("session" = [])),
    responses(
        (status = 200, description = "The settings", body = AutoView),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 503, description = "Error: library_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn settings(
    State(state): State<Arc<SignIn>>,
    headers: HeaderMap,
    auto: Arc<Auto>,
) -> Response {
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    let found = view(&auto).await;
    if let Err(error) = session(&state, &headers) {
        return error.into_response();
    }
    found
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/auto",
    description = "Saves the rules and the switch over every title. While it is on, Mediarr adds torrents to qBittorrent without asking, for the titles switched on.",
    security(("session" = [])),
    params(
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = AutoChoice,
    responses(
        (status = 200, description = "The settings as saved", body = AutoView),
        (status = 400, description = "Error: invalid_request", body = ErrorEnvelope),
        (status = 401, description = "Error: unauthorized", body = ErrorEnvelope),
        (status = 403, description = "Error: request_refused", body = ErrorEnvelope),
        (status = 408, description = "Error: request_timeout", body = ErrorEnvelope),
        (status = 503, description = "Error: library_not_stored", body = ErrorEnvelope),
    ),
))]
pub(super) async fn choose(
    State(state): State<Arc<SignIn>>,
    request: Request,
    auto: Arc<Auto>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let chosen: AutoChoice = match read(body).await {
        Ok(chosen) => chosen,
        Err(error) => return error.into_response(),
    };
    let Some(chosen) = chosen.state() else {
        return INVALID_REQUEST.into_response();
    };
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    // Nothing not yet admitted is sent once this has switched it off.
    match auto.choose(chosen).await {
        Some(()) => view(&auto).await,
        None => library::not_stored(),
    }
}

#[cfg_attr(test, utoipa::path(
    post, path = "/api/v1/library/{kind}/{id}/auto",
    description = "Switches automatic downloading on or off for a title. Switching on adds it to the library. For a show only episodes that air from that day are taken; a film, only after its release day.",
    security(("session" = [])),
    params(
        ("kind" = String, Path, description = "`movie` or `show`"),
        ("id" = String, Path, description = "TMDB's number"),
        ("Origin" = String, Header, description = "Mediarr's own origin"),
        ("X-Mediarr-Request" = String, Header, description = "1")
    ),
    request_body = AutoWish,
    responses(
        (status = 200, description = "The settings after the change", body = AutoView),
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
pub(super) async fn switch(
    State(state): State<Arc<SignIn>>,
    Path((kind, id)): Path<(String, String)>,
    request: Request,
    auto: Arc<Auto>,
) -> Response {
    let (parts, body) = request.into_parts();
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let wish: AutoWish = match read(body).await {
        Ok(wish) => wish,
        Err(error) => return error.into_response(),
    };
    let (kind, id) = match library::named(&kind, &id) {
        Ok(found) => found,
        Err(error) => return error.into_response(),
    };
    let mut released = None;
    if wish.auto {
        if let Err(problem) = auto.library.ensure(&auto.tmdb, kind, id).await {
            return library::not_added(problem);
        }
        if kind == Kind::Movie {
            match auto.tmdb.details(kind, id).await {
                Ok(details) => released = details.released,
                Err(problem) => return titles::failed(problem),
            }
        }
    }
    if let Err(error) = session(&state, &parts.headers) {
        return error.into_response();
    }
    let on = wish.auto;
    let since = auto::date(auto::now());
    let done = auto
        .library
        .with(move |store| {
            let kind = shelf::name(kind);
            if !on {
                return store.clear_auto_title(kind, id);
            }
            store.set_monitored(kind, id, true)?;
            // Switched on twice, the first day still counts.
            if store
                .auto_titles()?
                .iter()
                .any(|title| title.kind == kind && title.tmdb_id == id)
            {
                return Ok(());
            }
            store.set_auto_title(&AutoTitle {
                kind: kind.to_owned(),
                tmdb_id: id,
                since,
                released,
            })
        })
        .await;
    match done {
        Some(()) => view(&auto).await,
        None => library::not_added(AddError::NotStored),
    }
}
