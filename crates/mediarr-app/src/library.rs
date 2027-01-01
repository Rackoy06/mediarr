//! What the owner has and wants (ADR-021). Nothing here adds, changes or removes a torrent
//! or a file: qBittorrent is only asked how far along it is.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use crate::{
    qbittorrent::QBittorrent,
    storage::{StorageError, Store, TitleRow, UnitKey, UnitRow},
    tmdb::{self, Kind, Tmdb},
};

pub const MAX_TITLES: usize = 5000;

/// What a download is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    pub tmdb_id: u32,
    /// `None` for a film.
    pub season: Option<u32>,
    /// `None` for a whole season.
    pub episode: Option<u32>,
}

impl Target {
    pub fn key(&self) -> UnitKey<'static> {
        UnitKey {
            kind: name(self.kind),
            tmdb_id: self.tmdb_id,
            season: self.season.map_or(-1, i64::from),
            episode: self.episode.map_or(-1, i64::from),
        }
    }

    /// A film has neither number; an episode has its season.
    pub fn sound(&self) -> bool {
        match self.kind {
            Kind::Movie => self.season.is_none() && self.episode.is_none(),
            Kind::Show => self.season.is_some(),
        }
    }
}

pub const fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Movie => "movie",
        Kind::Show => "show",
    }
}

/// Why a title was not added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddError {
    Tmdb(tmdb::Error),
    Full,
    NotStored,
}

/// How a unit, or a title as a whole, stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// The owner said they have it.
    Have,
    /// qBittorrent finished it.
    Downloaded,
    /// Per cent.
    Downloading(u8),
    /// Sent, and qBittorrent cannot be asked or does not list it.
    Unknown,
    /// Some of a show's seasons or episodes are here.
    Partial,
    Wanted,
    Unmonitored,
}

#[derive(Debug)]
pub struct Unit {
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub state: State,
}

#[derive(Debug)]
pub struct Entry {
    pub row: TitleRow,
    pub state: State,
    pub units: Vec<Unit>,
}

/// Per hundred done, by hash, for the torrents qBittorrent listed.
type Seen = HashMap<String, f64>;

fn unit_state(unit: &UnitRow, client: Option<&str>, seen: &Seen) -> State {
    if unit.have {
        return State::Have;
    }
    let Some(hash) = &unit.hash else {
        return State::Wanted;
    };
    if unit.completed {
        return State::Downloaded;
    }
    match seen.get(hash) {
        Some(done) if unit.client.as_deref() == client => {
            // Below a hundred until it is whole.
            State::Downloading((done * 100.0).clamp(0.0, 99.0) as u8)
        }
        _ => State::Unknown,
    }
}

fn title_state(row: &TitleRow, units: &[Unit]) -> State {
    let done = |state: State| matches!(state, State::Have | State::Downloaded);
    let unasked = if row.monitored {
        State::Wanted
    } else {
        State::Unmonitored
    };
    if let Some(state) = units
        .iter()
        .map(|unit| unit.state)
        .find(|state| matches!(state, State::Downloading(_)))
        .or_else(|| {
            units
                .iter()
                .map(|unit| unit.state)
                .find(|state| *state == State::Unknown)
        })
    {
        return state;
    }
    if row.kind == "movie" {
        return units
            .iter()
            .map(|unit| unit.state)
            .find(|state| done(*state))
            .unwrap_or(unasked);
    }
    let seasons = units
        .iter()
        .filter(|unit| unit.episode.is_none() && unit.season.is_some_and(|number| number > 0))
        .filter(|unit| done(unit.state))
        .count();
    if row.seasons > 0 && seasons >= row.seasons as usize {
        State::Downloaded
    } else if units.iter().any(|unit| done(unit.state)) {
        State::Partial
    } else {
        unasked
    }
}

/// The database behind the library. Every call leaves the async threads.
pub struct Library {
    store: Arc<Mutex<Store>>,
}

impl Library {
    pub fn new(store: Arc<Mutex<Store>>) -> Self {
        Self { store }
    }

    pub async fn with<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, StorageError> + Send + 'static,
    ) -> Option<T> {
        let store = Arc::clone(&self.store);
        let done = tokio::task::spawn_blocking(move || {
            work(&mut store.lock().unwrap_or_else(PoisonError::into_inner))
        })
        .await;
        match done {
            Ok(Ok(value)) => Some(value),
            Ok(Err(error)) => {
                tracing::error!(%error, "the library could not be used");
                None
            }
            Err(_) => None,
        }
    }

    /// Makes sure a title is in the library, asking TMDB what it is if it is not.
    pub async fn ensure(&self, tmdb: &Tmdb, kind: Kind, id: u32) -> Result<(), AddError> {
        let titles = self
            .with(|store| store.library_titles())
            .await
            .ok_or(AddError::NotStored)?;
        if titles
            .iter()
            .any(|title| title.kind == name(kind) && title.tmdb_id == id)
        {
            return Ok(());
        }
        if titles.len() >= MAX_TITLES {
            return Err(AddError::Full);
        }
        let found = tmdb.details(kind, id).await.map_err(AddError::Tmdb)?.title;
        let seasons = match kind {
            Kind::Movie => 0,
            Kind::Show => tmdb
                .seasons(id)
                .await
                .map_err(AddError::Tmdb)?
                .iter()
                .filter(|season| season.number > 0)
                .count(),
        };
        let row = TitleRow {
            kind: name(kind).to_owned(),
            tmdb_id: id,
            title: found.title,
            year: found.year,
            poster: found.poster,
            anime: found.anime,
            monitored: true,
            seasons: u32::try_from(seasons).unwrap_or(u32::MAX),
        };
        self.with(move |store| store.add_title(&row))
            .await
            .ok_or(AddError::NotStored)
    }

    /// Everything, as it stands now. qBittorrent is asked only about what is unfinished;
    /// where it cannot answer, what was last seen stays.
    pub async fn list(&self, client: &QBittorrent) -> Option<Vec<Entry>> {
        let (titles, units) = self
            .with(|store| Ok((store.library_titles()?, store.library_units()?)))
            .await?;
        let settings = client.current();
        let url = settings.as_ref().map(|found| found.url.as_str());
        let mut waiting: Vec<&str> = units
            .iter()
            .filter(|unit| !unit.completed && !unit.have && unit.client.as_deref() == url)
            .filter_map(|unit| unit.hash.as_deref())
            .collect();
        waiting.sort_unstable();
        waiting.dedup();
        let mut seen = Seen::new();
        if let Some(settings) = &settings
            && !waiting.is_empty()
            && let Ok(session) = client.session(settings).await
            && let Ok(found) = client.progress(settings, &session, &waiting).await
        {
            seen = found.into_iter().collect();
        }
        // Finished is written down, so that it stays so once the torrent is removed.
        let finished: Vec<UnitRow> = units
            .iter()
            .filter(|unit| !unit.completed && unit.client.as_deref() == url)
            .filter(|unit| {
                unit.hash
                    .as_ref()
                    .and_then(|hash| seen.get(hash))
                    .is_some_and(|done| *done >= 1.0)
            })
            .cloned()
            .collect();
        let mut units = units;
        if !finished.is_empty() {
            for unit in &mut units {
                if finished.contains(unit) {
                    unit.completed = true;
                }
            }
            self.with(move |store| {
                for unit in &finished {
                    store.set_completed(UnitKey {
                        kind: &unit.kind,
                        tmdb_id: unit.tmdb_id,
                        season: unit.season,
                        episode: unit.episode,
                    })?;
                }
                Ok(())
            })
            .await?;
        }
        Some(
            titles
                .into_iter()
                .map(|row| {
                    let units: Vec<Unit> = units
                        .iter()
                        .filter(|unit| unit.kind == row.kind && unit.tmdb_id == row.tmdb_id)
                        .map(|unit| Unit {
                            season: u32::try_from(unit.season).ok(),
                            episode: u32::try_from(unit.episode).ok(),
                            state: unit_state(unit, url, &seen),
                        })
                        .collect();
                    Entry {
                        state: title_state(&row, &units),
                        row,
                        units,
                    }
                })
                .collect(),
        )
    }
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;
