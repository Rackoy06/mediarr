//! Downloading what is wanted without being asked each time (ADR-022). Off unless switched
//! on both here and for the title.
//!
//! One pass runs at a time. A unit is reserved in the database before anything is sent,
//! behind the same hold as a download by hand, and a reservation is given back only where
//! it is certain that nothing left Mediarr. Being switched on is also held in memory only,
//! so that a restart, an update or a restored backup always leaves it off.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    downloads::{self, Downloads, Still},
    library::{self, Library, Target},
    prowlarr::{Link, Prowlarr, Release},
    qbittorrent::{self, Sort},
    release_name::{self, Wanted},
    storage::{AutoState, AutoTitle, StorageError, Store, TitleRow, UnitKey, UnitRow},
    tmdb::{Kind, Tmdb},
};

/// Automatic downloads in any 24 hours.
pub const DAILY_CAP: u32 = 10;
/// Searches in one pass.
const SEARCHES: usize = 10;
const AGAIN: i64 = 6 * 60 * 60;
const DAY: i64 = 24 * 60 * 60;
const EVERY: Duration = Duration::from_secs(15 * 60);
const FIRST: Duration = Duration::from_secs(60);
const GIB: u64 = 1024 * 1024 * 1024;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

/// `YYYY-MM-DD` in UTC, by Howard Hinnant's civil-from-days.
pub fn date(seconds: i64) -> String {
    let day = seconds.div_euclid(DAY) + 719_468;
    let era = day.div_euclid(146_097);
    let of_era = day - era * 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// One thing to look for.
struct Seek {
    title: TitleRow,
    target: Target,
}

pub struct Auto {
    pub(crate) library: Arc<Library>,
    pub(crate) downloads: Arc<Downloads>,
    prowlarr: Arc<Prowlarr>,
    pub(crate) tmdb: Arc<Tmdb>,
    /// One pass at a time.
    running: tokio::sync::Mutex<()>,
    /// Switched on by the administrator since this process started.
    armed: Arc<AtomicBool>,
}

impl Auto {
    pub fn new(
        library: Arc<Library>,
        downloads: Arc<Downloads>,
        prowlarr: Arc<Prowlarr>,
        tmdb: Arc<Tmdb>,
    ) -> Self {
        Self {
            library,
            downloads,
            prowlarr,
            tmdb,
            running: tokio::sync::Mutex::new(()),
            armed: Arc::default(),
        }
    }

    /// Runs a pass now and then until the process ends.
    pub fn run(self: Arc<Self>) {
        tokio::spawn(async move {
            tokio::time::sleep(FIRST).await;
            loop {
                self.pass(now()).await;
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    async fn state(&self) -> Option<AutoState> {
        self.library.with(|store| store.auto_state()).await
    }

    /// Whether the switch over every title has been set since this process started.
    pub fn armed(&self) -> bool {
        self.armed.load(Ordering::SeqCst)
    }

    /// Saves what the administrator chose.
    pub async fn choose(&self, chosen: AutoState) -> Option<()> {
        // Off at once, whether or not it can be written; on only once it is.
        if !chosen.enabled {
            self.armed.store(false, Ordering::SeqCst);
        }
        let enabled = chosen.enabled;
        self.library
            .with(move |store| store.set_auto_state(&chosen))
            .await?;
        self.armed.store(enabled, Ordering::SeqCst);
        Some(())
    }

    /// Looks for whatever is due. Stops at the first provider that fails.
    pub async fn pass(&self, at: i64) {
        let _turn = self.running.lock().await;
        if !self.armed() || self.state().await.is_none_or(|state| !state.enabled) {
            return;
        }
        let Some((titles, autos)) = self
            .library
            .with(|store| Ok((store.library_titles()?, store.auto_titles()?)))
            .await
        else {
            return;
        };
        let mut searches = 0;
        for auto in autos {
            let Some(title) = titles
                .iter()
                .find(|title| title.kind == auto.kind && title.tmdb_id == auto.tmdb_id)
            else {
                continue;
            };
            if !title.monitored {
                continue;
            }
            let Some(wanted) = self.due(title, &auto, at).await else {
                continue;
            };
            for seek in wanted {
                if searches == SEARCHES {
                    return;
                }
                let key = seek.target.key();
                let Some(last) = self.library.with(move |store| store.searched_at(key)).await
                else {
                    return;
                };
                if last.is_some_and(|last| at - last < AGAIN) {
                    continue;
                }
                searches += 1;
                if !self.seek(&seek, at).await {
                    return;
                }
            }
        }
    }

    /// The units of a title that may be sought now.
    async fn due(&self, title: &TitleRow, auto: &AutoTitle, at: i64) -> Option<Vec<Seek>> {
        let today = date(at);
        let (units, grabbed) = self
            .library
            .with(|store| Ok((store.library_units()?, store.auto_grabbed()?)))
            .await?;
        let own: Vec<&UnitRow> = units
            .iter()
            .filter(|unit| unit.kind == title.kind && unit.tmdb_id == title.tmdb_id)
            .collect();
        let free = |season: i64, episode: i64| {
            let taken = own.iter().any(|unit| {
                unit.season == season
                    && (unit.episode == episode || unit.episode == -1)
                    && (unit.have || unit.hash.is_some())
            });
            let sent = grabbed.iter().any(|one| {
                (one.kind.as_str(), one.tmdb_id, one.season, one.episode)
                    == (title.kind.as_str(), title.tmdb_id, season, episode)
            });
            !taken && !sent
        };
        let seek = |kind, season, episode| Seek {
            title: title.clone(),
            target: Target {
                kind,
                tmdb_id: title.tmdb_id,
                season,
                episode,
            },
        };
        if title.kind == library::name(Kind::Movie) {
            // Strictly after its release day.
            let out = auto
                .released
                .as_deref()
                .is_some_and(|day| day < today.as_str());
            return Some(if out && free(-1, -1) {
                vec![seek(Kind::Movie, None, None)]
            } else {
                Vec::new()
            });
        }
        // A show's episodes are asked of TMDB, so not at every pass.
        let key = UnitKey {
            kind: library::name(Kind::Show),
            tmdb_id: title.tmdb_id,
            season: -2,
            episode: -2,
        };
        let last = self
            .library
            .with(move |store| store.searched_at(key))
            .await?;
        if last.is_some_and(|last| at - last < AGAIN) {
            return Some(Vec::new());
        }
        let seasons = self.tmdb.seasons(title.tmdb_id).await.ok()?;
        let mut regular: Vec<u32> = seasons
            .iter()
            .map(|season| season.number)
            .filter(|number| *number > 0)
            .collect();
        regular.sort_unstable();
        let mut wanted = Vec::new();
        // New episodes are in the latest seasons.
        for season in regular.into_iter().rev().take(2) {
            let episodes = self.tmdb.episodes(title.tmdb_id, season).await.ok()?;
            for episode in episodes {
                let aired = episode
                    .aired
                    .as_deref()
                    .is_some_and(|day| day >= auto.since.as_str() && day < today.as_str());
                if aired && free(i64::from(season), i64::from(episode.number)) {
                    wanted.push(seek(Kind::Show, Some(season), Some(episode.number)));
                }
            }
        }
        // Noted only once TMDB has answered. Units have their own wait.
        if wanted.len() <= SEARCHES {
            self.library
                .with(move |store| store.set_searched(key, at))
                .await?;
        }
        Some(wanted)
    }

    /// Searches for one unit and sends the best release, if any will do. False where the
    /// pass should stop.
    async fn seek(&self, seek: &Seek, at: i64) -> bool {
        let key = seek.target.key();
        if self
            .library
            .with(move |store| store.set_searched(key, at))
            .await
            .is_none()
        {
            return false;
        }
        let title = seek.title.title.as_str();
        let query = match (seek.target.season, seek.target.episode) {
            (Some(season), Some(episode)) => format!("{title} S{season:02}E{episode:02}"),
            _ => match seek.title.year {
                Some(year) => format!("{title} {year}"),
                // A film without a year cannot be told from its remakes.
                None => return true,
            },
        };
        let releases = match self.prowlarr.search(&query).await {
            Ok(releases) => releases,
            Err(error) => {
                tracing::warn!(?error, "automatic search failed; trying again later");
                return false;
            }
        };
        let Some(state) = self.state().await else {
            return false;
        };
        let Some((link, sort)) = best(releases, seek, &state) else {
            return true;
        };
        let target = seek.target;
        let admit = || async move { self.admit(target, &state, at).await };
        match self.downloads.automatic(link, sort, target, admit).await {
            None => true,
            Some(Ok(_)) => {
                tracing::info!(title, "sent a release automatically");
                true
            }
            Some(Err(error)) => {
                tracing::warn!(title, ?error, "an automatic download did not go through");
                if nothing_sent(error) {
                    let _ = self.library.with(move |store| store.release(key)).await;
                }
                matches!(error, downloads::Error::Torrent(_))
            }
        }
    }

    /// Behind the hold that a download by hand also takes: still switched on, the same
    /// rules, still wanted, and the reservation made. What comes back is asked again just
    /// before the torrent leaves.
    async fn admit(&self, target: Target, used: &AutoState, at: i64) -> Option<Still> {
        let key = target.key();
        let (armed, profile) = (Arc::clone(&self.armed), used.clone());
        let reserved = self
            .library
            .with(move |store| {
                if !permitted(store, key, &profile, &armed)? {
                    return Ok(false);
                }
                let taken = store.library_units()?.iter().any(|unit| {
                    unit.kind == key.kind
                        && unit.tmdb_id == key.tmdb_id
                        && unit.season == key.season
                        && (unit.episode == key.episode || unit.episode == -1)
                        && (unit.have || unit.hash.is_some())
                });
                Ok(!taken && store.reserve(key, at, at - DAY, DAILY_CAP)?)
            })
            .await?;
        let (library, armed, profile) = (
            Arc::clone(&self.library),
            Arc::clone(&self.armed),
            used.clone(),
        );
        reserved.then(|| -> Still {
            Box::pin(async move {
                library
                    .with(move |store| {
                        // By now the unit's link is this send's own; "I have it" is not.
                        Ok(permitted(store, key, &profile, &armed)? && !had(store, key)?)
                    })
                    .await
                    == Some(true)
            })
        })
    }
}

/// Whether the unit, or the whole season it is in, is marked as had.
fn had(store: &Store, key: UnitKey<'_>) -> Result<bool, StorageError> {
    Ok(store.library_units()?.iter().any(|unit| {
        unit.kind == key.kind
            && unit.tmdb_id == key.tmdb_id
            && unit.season == key.season
            && (unit.episode == key.episode || unit.episode == -1)
            && unit.have
    }))
}

/// Both switches on, the rules unchanged and the title still wanted.
fn permitted(
    store: &Store,
    key: UnitKey<'_>,
    used: &AutoState,
    armed: &AtomicBool,
) -> Result<bool, StorageError> {
    Ok(armed.load(Ordering::SeqCst)
        && store.auto_state()? == *used
        && used.enabled
        && store
            .auto_titles()?
            .iter()
            .any(|title| title.kind == key.kind && title.tmdb_id == key.tmdb_id)
        && store
            .library_titles()?
            .iter()
            .any(|title| title.kind == key.kind && title.tmdb_id == key.tmdb_id && title.monitored))
}

/// Whether the failure happened before anything could have reached qBittorrent.
fn nothing_sent(error: downloads::Error) -> bool {
    use downloads::Error;
    matches!(
        error,
        Error::Prowlarr(_)
            | Error::Torrent(_)
            | Error::Rejected
            | Error::Claimed
            | Error::Elsewhere
            | Error::Withdrawn
            | Error::Client(
                qbittorrent::Error::Refused
                    | qbittorrent::Error::NoCategory
                    | qbittorrent::Error::Outbound(_)
            )
    )
}

/// The highest picture, then the most seeds, among those that pass every rule.
fn best(releases: Vec<Release>, seek: &Seek, state: &AutoState) -> Option<(Link, Sort)> {
    let title = &seek.title;
    let allowed: Vec<u32> = state
        .resolutions
        .split(',')
        .filter_map(|height| height.parse().ok())
        .collect();
    let (wanted, most, sort) = match (seek.target.season, seek.target.episode) {
        (Some(season), Some(episode)) => (
            Wanted::Episode {
                title: &title.title,
                year: title.year,
                season,
                episode,
            },
            state.episode_gib,
            Sort::Show,
        ),
        _ => (
            Wanted::Film {
                title: &title.title,
                year: title.year?,
            },
            state.film_gib,
            Sort::Film,
        ),
    };
    releases
        .into_iter()
        .filter_map(|release| {
            let height = release_name::matches(&release.title, wanted)?;
            let seeds = release.seeders?;
            let fits = release.size? <= u64::from(most) * GIB;
            let kind =
                release.sort == Some(sort) || (title.anime && release.sort == Some(Sort::Anime));
            (allowed.contains(&height) && seeds >= state.min_seeds && fits && kind)
                .then_some(((height, seeds), release.link?))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, link)| (link, if title.anime { Sort::Anime } else { sort }))
}

#[cfg(test)]
#[path = "auto_tests.rs"]
mod tests;
