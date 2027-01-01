//! Looking up films and shows on TMDB (ADR-019), with the operator's own read access
//! token. Anime is listed among both. Nothing here downloads or keeps a title.
//!
//! The token lives in [`FILE`] and goes to [`API`] only. Posters come from [`IMAGES`],
//! which never sees it.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::sync::{OnceCell, Semaphore};
use zeroize::Zeroizing;

use crate::{
    outbound::{self, Client, Endpoint, encoded},
    secretfile::{self, Failed},
    torznab::ParseError,
};

pub const FILE: &str = "tmdb.json";
const TEMPORARY: &str = "tmdb.json.tmp";
const API: &str = "https://api.themoviedb.org";
const IMAGES: &str = "https://image.tmdb.org";
const POSTER_PATH: &str = "/t/p/w342/";
/// The wide picture behind a title.
const BACKDROP_PATH: &str = "/t/p/w780/";
const MAX_CAST: usize = 18;
const MAX_SIMILAR: usize = 12;
const MAX_GENRES: usize = 10;
const MAX_MAKERS: usize = 5;
const MAX_TITLES: usize = 40;
const MAX_SEASONS: usize = 200;
const MAX_EPISODES: usize = 2000;
const MAX_NAME: usize = 300;
const MAX_OVERVIEW: usize = 2000;
/// Posters fetched at once.
const AT_ONCE: usize = 4;
/// How long a poster waits its turn before the page shows none.
const POSTER_WAIT: Duration = Duration::from_secs(10);
const ANIMATION: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NotSet,
    /// Not a token that could be sent.
    Token,
    Busy,
    NotStored,
    Outbound(outbound::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Show,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Title {
    pub kind: Kind,
    pub id: u32,
    pub title: String,
    pub year: Option<u16>,
    pub overview: String,
    /// The file name TMDB gave, checked.
    pub poster: Option<String>,
    pub anime: bool,
}

/// What a title's own page shows.
#[derive(Debug, PartialEq, Eq)]
pub struct Details {
    pub title: Title,
    pub tagline: String,
    /// TMDB users' average out of 100, once anyone has voted.
    pub score: Option<u8>,
    pub votes: u32,
    /// Minutes, for a film.
    pub runtime: Option<u32>,
    pub genres: Vec<String>,
    /// The directors of a film, or the creators of a show.
    pub makers: Vec<String>,
    pub backdrop: Option<String>,
    /// A film's release date, where a whole one is given.
    pub released: Option<String>,
    pub cast: Vec<Person>,
    /// What TMDB recommends to whoever liked this.
    pub similar: Vec<Title>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub role: String,
    pub photo: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Season {
    pub number: u32,
    pub name: String,
    pub episodes: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Episode {
    pub number: u32,
    pub name: String,
    pub aired: Option<String>,
}

pub struct Poster {
    pub kind: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    token: String,
}

type Current = Arc<Mutex<Option<Arc<Endpoint>>>>;

fn locked(current: &Current) -> MutexGuard<'_, Option<Arc<Endpoint>>> {
    current.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Tmdb {
    directory: PathBuf,
    client: OnceCell<Arc<Client>>,
    current: Current,
    changing: Arc<Semaphore>,
    /// One lookup at a time, in turn.
    asking: tokio::sync::Mutex<()>,
    posters: Vec<Endpoint>,
    poster_slots: Semaphore,
    #[cfg(test)]
    test_api: Option<String>,
}

impl Tmdb {
    /// Reads the saved token, if there is a usable one.
    pub fn new(directory: &Path) -> Self {
        let tmdb = Self {
            directory: directory.to_owned(),
            client: OnceCell::new(),
            current: Current::default(),
            changing: Arc::new(Semaphore::new(1)),
            asking: tokio::sync::Mutex::new(()),
            posters: (0..AT_ONCE)
                .filter_map(|_| Endpoint::images(IMAGES).ok())
                .collect(),
            poster_slots: Semaphore::new(AT_ONCE),
            #[cfg(test)]
            test_api: None,
        };
        match secretfile::load::<Stored>(&directory.join(FILE)) {
            Ok(Some(stored)) => match tmdb.endpoint(Zeroizing::new(stored.token)) {
                Ok(endpoint) => *locked(&tmdb.current) = Some(Arc::new(endpoint)),
                Err(_) => tracing::warn!("{FILE} holds an unusable token"),
            },
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "{FILE} was not read; enter the token again"),
        }
        tmdb
    }

    /// Asking a stand-in on loopback instead.
    #[cfg(test)]
    pub(crate) fn under_test(directory: &Path, url: String) -> Self {
        let mut tmdb = Self::new(directory);
        tmdb.test_api = Some(url);
        tmdb
    }

    fn endpoint(&self, token: Zeroizing<String>) -> Result<Endpoint, Error> {
        #[cfg(test)]
        if let Some(url) = &self.test_api {
            let mut endpoint = Endpoint::bearer(url, token).map_err(|_| Error::Token)?;
            endpoint.allow_loopback();
            return Ok(endpoint);
        }
        Endpoint::bearer(API, token).map_err(|_| Error::Token)
    }

    pub fn configured(&self) -> bool {
        locked(&self.current).is_some()
    }

    async fn client(&self) -> Result<Arc<Client>, Error> {
        // Reading the trusted certificates blocks.
        self.client
            .get_or_try_init(|| async {
                tokio::task::spawn_blocking(|| Arc::new(Client::new()))
                    .await
                    .map_err(|_| Error::Outbound(outbound::Error::Protocol))
            })
            .await
            .cloned()
    }

    async fn ask<T: DeserializeOwned + Send + 'static>(
        &self,
        endpoint: &Endpoint,
        target: String,
    ) -> Result<T, Error> {
        let client = self.client().await?;
        let _turn = self.asking.lock().await;
        client
            .json(endpoint, target, |body| {
                serde_json::from_slice(body).map_err(|_| ParseError::Unexpected)
            })
            .await
            .map_err(Error::Outbound)
    }

    /// Saves the token if TMDB accepts it.
    pub async fn connect(&self, token: Zeroizing<String>) -> Result<(), Error> {
        #[derive(Deserialize)]
        struct Accepted {
            success: bool,
        }
        let changing = Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let token = Zeroizing::new(token.trim().to_owned());
        let endpoint = self.endpoint(token.clone())?;
        let accepted: Accepted = self.ask(&endpoint, "/3/authentication".to_owned()).await?;
        if !accepted.success {
            return Err(Error::Outbound(outbound::Error::Refused(401)));
        }
        let (directory, current) = (self.directory.clone(), Arc::clone(&self.current));
        // Owns the turn and both halves of the change, whatever the caller does.
        tokio::task::spawn_blocking(move || {
            let _changing = changing;
            let stored = Stored {
                token: token.to_string(),
            };
            match secretfile::save(&directory, FILE, TEMPORARY, &stored) {
                Ok(()) => {
                    *locked(&current) = Some(Arc::new(endpoint));
                    Ok(())
                }
                Err(Failed::Unchanged(error) | Failed::Unsure(error)) => {
                    tracing::error!(%error, "the TMDB token was not saved");
                    Err(Error::NotStored)
                }
            }
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

    pub async fn forget(&self) -> Result<(), Error> {
        let changing = Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let (directory, current) = (self.directory.clone(), Arc::clone(&self.current));
        tokio::task::spawn_blocking(move || {
            let _changing = changing;
            match fs::remove_file(directory.join(FILE)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::error!(%error, "the TMDB token was not removed");
                    return Err(Error::NotStored);
                }
            }
            *locked(&current) = None;
            secretfile::sync(&directory).map_err(|_: io::Error| Error::NotStored)
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

    fn current(&self) -> Result<Arc<Endpoint>, Error> {
        locked(&self.current).clone().ok_or(Error::NotSet)
    }

    /// Films and shows of that name, in TMDB's order.
    pub async fn search(&self, text: &str) -> Result<Vec<Title>, Error> {
        let endpoint = self.current()?;
        let target = format!(
            "/3/search/multi?include_adult=false&page=1&query={}",
            encoded(text)
        );
        let found: Found = self.ask(&endpoint, target).await?;
        Ok(found
            .results
            .into_iter()
            .filter_map(|listed| listed.title(None))
            .take(MAX_TITLES)
            .collect())
    }

    /// What TMDB lists as trending this week, to show before anything is searched.
    pub async fn trending(&self) -> Result<Vec<Title>, Error> {
        let endpoint = self.current()?;
        let found: Found = self
            .ask(&endpoint, "/3/trending/all/week".to_owned())
            .await?;
        Ok(found
            .results
            .into_iter()
            .filter_map(|listed| listed.title(None))
            .take(MAX_TITLES)
            .collect())
    }

    pub async fn details(&self, kind: Kind, id: u32) -> Result<Details, Error> {
        let endpoint = self.current()?;
        let (path, credits) = match kind {
            Kind::Movie => ("movie", "credits"),
            // A show's cast over all its seasons.
            Kind::Show => ("tv", "aggregate_credits"),
        };
        let target = format!("/3/{path}/{id}?append_to_response={credits},recommendations");
        let found: Full = self.ask(&endpoint, target).await?;
        found
            .details(kind)
            .ok_or(Error::Outbound(outbound::Error::Protocol))
    }

    pub async fn seasons(&self, show: u32) -> Result<Vec<Season>, Error> {
        let endpoint = self.current()?;
        let found: Show = self.ask(&endpoint, format!("/3/tv/{show}")).await?;
        Ok(found
            .seasons
            .into_iter()
            .take(MAX_SEASONS)
            .map(|season| Season {
                number: season.season_number,
                name: clean(season.name, MAX_NAME),
                episodes: season.episode_count.unwrap_or(0),
            })
            .collect())
    }

    pub async fn episodes(&self, show: u32, season: u32) -> Result<Vec<Episode>, Error> {
        let endpoint = self.current()?;
        let found: Detail = self
            .ask(&endpoint, format!("/3/tv/{show}/season/{season}"))
            .await?;
        Ok(found
            .episodes
            .into_iter()
            .take(MAX_EPISODES)
            .map(|episode| Episode {
                number: episode.episode_number,
                name: clean(episode.name, MAX_NAME),
                aired: episode.air_date.filter(|date| is_date(date)),
            })
            .collect())
    }

    /// A poster by the file name a lookup gave. Only while TMDB is set up.
    pub async fn poster(&self, file: &str) -> Result<Poster, Error> {
        self.picture(POSTER_PATH, file).await
    }

    pub async fn backdrop(&self, file: &str) -> Result<Poster, Error> {
        self.picture(BACKDROP_PATH, file).await
    }

    async fn picture(&self, path: &str, file: &str) -> Result<Poster, Error> {
        self.current()?;
        if !is_poster(file) {
            return Err(Error::Outbound(outbound::Error::Address));
        }
        let _slot = tokio::time::timeout(POSTER_WAIT, self.poster_slots.acquire())
            .await
            .map_err(|_| Error::Busy)?
            .map_err(|_| Error::Busy)?;
        let client = self.client().await?;
        let target = format!("{path}{file}");
        // Holding a slot, one of the endpoints is free.
        for endpoint in &self.posters {
            match client.json(endpoint, target.clone(), raster).await {
                Err(outbound::Error::Busy) => {}
                found => return found.map_err(Error::Outbound),
            }
        }
        Err(Error::Busy)
    }
}

/// One name, as TMDB gives them: nothing that could be another path or address.
fn is_poster(file: &str) -> bool {
    file.rsplit_once('.').is_some_and(|(name, kind)| {
        (1..=64).contains(&name.len())
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
            && matches!(kind, "jpg" | "png")
    })
}

/// The checked file name in a path TMDB gave.
fn image(path: Option<String>) -> Option<String> {
    path.and_then(|path| path.strip_prefix('/').map(str::to_owned))
        .filter(|file| is_poster(file))
}

/// A JPEG or PNG by its first bytes, whatever the reply called itself.
fn raster(body: &[u8]) -> Result<Poster, ParseError> {
    let kind = if body.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if body.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else {
        return Err(ParseError::Unexpected);
    };
    Ok(Poster {
        kind,
        bytes: body.to_vec(),
    })
}

fn clean(text: Option<String>, most: usize) -> String {
    text.unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn is_date(text: &str) -> bool {
    text.len() == 10
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-')
}

#[derive(Deserialize)]
struct Found {
    results: Vec<Listed>,
}

/// A film, a show or a person; only the first two are kept.
#[derive(Deserialize)]
struct Listed {
    id: u32,
    media_type: Option<String>,
    title: Option<String>,
    name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    original_language: Option<String>,
    genre_ids: Option<Vec<u32>>,
    adult: Option<bool>,
}

impl Listed {
    /// `page` says what is listed where TMDB leaves it out.
    fn title(self, page: Option<Kind>) -> Option<Title> {
        let said = self.media_type.as_deref().or(page.map(|kind| match kind {
            Kind::Movie => "movie",
            Kind::Show => "tv",
        }))?;
        let (kind, title, date) = match said {
            "movie" => (Kind::Movie, self.title, self.release_date),
            "tv" => (Kind::Show, self.name, self.first_air_date),
            _ => return None,
        };
        let title = clean(title, MAX_NAME);
        if title.is_empty() || self.adult == Some(true) {
            return None;
        }
        Some(Title {
            kind,
            id: self.id,
            title,
            year: date.and_then(|date| date.get(..4)?.parse().ok()),
            overview: clean(self.overview, MAX_OVERVIEW),
            poster: image(self.poster_path),
            anime: self.original_language.as_deref() == Some("ja")
                && self.genre_ids.is_some_and(|ids| ids.contains(&ANIMATION)),
        })
    }
}

/// A film or a show with its credits and recommendations appended.
#[derive(Deserialize)]
struct Full {
    id: u32,
    title: Option<String>,
    name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    original_language: Option<String>,
    genres: Option<Vec<Named>>,
    vote_average: Option<f64>,
    vote_count: Option<u32>,
    runtime: Option<u32>,
    created_by: Option<Vec<Named>>,
    credits: Option<Credits>,
    aggregate_credits: Option<Credits>,
    recommendations: Option<Found>,
}

#[derive(Deserialize)]
struct Named {
    id: Option<u32>,
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct Credits {
    #[serde(default)]
    cast: Vec<Credit>,
    #[serde(default)]
    crew: Vec<Credit>,
}

#[derive(Deserialize)]
struct Credit {
    name: Option<String>,
    character: Option<String>,
    roles: Option<Vec<Role>>,
    job: Option<String>,
    profile_path: Option<String>,
}

#[derive(Deserialize)]
struct Role {
    character: Option<String>,
}

impl Full {
    fn details(self, kind: Kind) -> Option<Details> {
        let genres = self.genres.unwrap_or_default();
        let listed = Listed {
            id: self.id,
            media_type: None,
            title: self.title,
            name: self.name,
            release_date: self.release_date,
            first_air_date: self.first_air_date,
            overview: self.overview,
            poster_path: self.poster_path,
            original_language: self.original_language,
            genre_ids: Some(genres.iter().filter_map(|genre| genre.id).collect()),
            adult: None,
        };
        let credits = self.credits.or(self.aggregate_credits).unwrap_or_default();
        let names = |named: Vec<Named>, most: usize| -> Vec<String> {
            named
                .into_iter()
                .map(|named| clean(named.name, MAX_NAME))
                .filter(|name| !name.is_empty())
                .take(most)
                .collect()
        };
        let makers = match kind {
            Kind::Show => self.created_by.unwrap_or_default(),
            Kind::Movie => credits
                .crew
                .into_iter()
                .filter(|credit| credit.job.as_deref() == Some("Director"))
                .map(|credit| Named {
                    id: None,
                    name: credit.name,
                })
                .collect(),
        };
        let votes = self.vote_count.unwrap_or(0);
        let released = listed.release_date.clone().filter(|date| is_date(date));
        Some(Details {
            title: listed.title(Some(kind))?,
            tagline: clean(self.tagline, MAX_NAME),
            score: self
                .vote_average
                .filter(|_| votes > 0)
                // In range after the clamp.
                .map(|average| (average * 10.0).round().clamp(0.0, 100.0) as u8),
            votes,
            runtime: self.runtime.filter(|minutes| *minutes > 0),
            genres: names(genres, MAX_GENRES),
            makers: names(makers, MAX_MAKERS),
            backdrop: image(self.backdrop_path),
            released,
            cast: credits
                .cast
                .into_iter()
                .filter_map(|credit| {
                    let name = clean(credit.name, MAX_NAME);
                    let role = credit.character.or_else(|| {
                        credit
                            .roles
                            .and_then(|roles| roles.into_iter().find_map(|role| role.character))
                    });
                    (!name.is_empty()).then(|| Person {
                        name,
                        role: clean(role, MAX_NAME),
                        photo: image(credit.profile_path),
                    })
                })
                .take(MAX_CAST)
                .collect(),
            similar: self
                .recommendations
                .map(|found| found.results)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|listed| listed.title(Some(kind)))
                .take(MAX_SIMILAR)
                .collect(),
        })
    }
}

#[derive(Deserialize)]
struct Show {
    seasons: Vec<ShowSeason>,
}

#[derive(Deserialize)]
struct ShowSeason {
    season_number: u32,
    name: Option<String>,
    episode_count: Option<u32>,
}

#[derive(Deserialize)]
struct Detail {
    episodes: Vec<DetailEpisode>,
}

#[derive(Deserialize)]
struct DetailEpisode {
    episode_number: u32,
    name: Option<String>,
    air_date: Option<String>,
}

#[cfg(test)]
#[path = "tmdb_tests.rs"]
mod tests;
