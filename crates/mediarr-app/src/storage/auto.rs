//! The tables of automatic downloading (ADR-022).

use rusqlite::{OptionalExtension, params};

use super::{StorageError, Store, UnitKey, database};

/// Where nothing has been saved, automatic downloading is off with these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoState {
    pub enabled: bool,
    /// Picture heights, comma separated.
    pub resolutions: String,
    pub film_gib: u32,
    pub episode_gib: u32,
    pub min_seeds: u32,
}

impl Default for AutoState {
    fn default() -> Self {
        Self {
            enabled: false,
            resolutions: "1080,720".to_owned(),
            film_gib: 15,
            episode_gib: 4,
            min_seeds: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoTitle {
    pub kind: String,
    pub tmdb_id: u32,
    /// The day it was switched on, as `YYYY-MM-DD`.
    pub since: String,
    /// A film's release date, where TMDB gave a whole one.
    pub released: Option<String>,
}

/// A unit reserved for an automatic send.
#[derive(Debug)]
pub struct AutoGrab {
    pub kind: String,
    pub tmdb_id: u32,
    pub season: i64,
    pub episode: i64,
    /// When, in seconds since 1970.
    pub at: i64,
}

impl Store {
    pub fn auto_state(&self) -> Result<AutoState, StorageError> {
        self.connection
            .query_row(
                "SELECT enabled, resolutions, film_gib, episode_gib, min_seeds
                 FROM auto_state WHERE id = 1",
                [],
                |row| {
                    Ok(AutoState {
                        enabled: row.get(0)?,
                        resolutions: row.get(1)?,
                        film_gib: row.get(2)?,
                        episode_gib: row.get(3)?,
                        min_seeds: row.get(4)?,
                    })
                },
            )
            .optional()
            .map(Option::unwrap_or_default)
            .map_err(database("read the automatic settings"))
    }

    pub fn set_auto_state(&mut self, state: &AutoState) -> Result<(), StorageError> {
        self.connection
            .execute(
                "INSERT OR REPLACE INTO auto_state
                 (id, enabled, resolutions, film_gib, episode_gib, min_seeds)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5)",
                params![
                    state.enabled,
                    state.resolutions,
                    state.film_gib,
                    state.episode_gib,
                    state.min_seeds
                ],
            )
            .map(drop)
            .map_err(database("save the automatic settings"))
    }

    pub fn auto_titles(&self) -> Result<Vec<AutoTitle>, StorageError> {
        self.connection
            .prepare(
                "SELECT kind, tmdb_id, since, released FROM auto_titles ORDER BY kind, tmdb_id",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok(AutoTitle {
                            kind: row.get(0)?,
                            tmdb_id: row.get(1)?,
                            since: row.get(2)?,
                            released: row.get(3)?,
                        })
                    })?
                    .collect()
            })
            .map_err(database("read the automatic titles"))
    }

    pub fn set_auto_title(&mut self, title: &AutoTitle) -> Result<(), StorageError> {
        self.connection
            .execute(
                "INSERT OR REPLACE INTO auto_titles (kind, tmdb_id, since, released)
                 VALUES (?1, ?2, ?3, ?4)",
                params![title.kind, title.tmdb_id, title.since, title.released],
            )
            .map(drop)
            .map_err(database("change the automatic titles"))
    }

    pub fn clear_auto_title(&mut self, kind: &str, tmdb_id: u32) -> Result<(), StorageError> {
        self.connection
            .execute(
                "DELETE FROM auto_titles WHERE kind = ?1 AND tmdb_id = ?2",
                params![kind, tmdb_id],
            )
            .map(drop)
            .map_err(database("change the automatic titles"))
    }

    pub fn searched_at(&self, unit: UnitKey<'_>) -> Result<Option<i64>, StorageError> {
        self.connection
            .query_row(
                "SELECT at FROM auto_searches
                 WHERE kind = ?1 AND tmdb_id = ?2 AND season = ?3 AND episode = ?4",
                params![unit.kind, unit.tmdb_id, unit.season, unit.episode],
                |row| row.get(0),
            )
            .optional()
            .map_err(database("read the automatic searches"))
    }

    pub fn set_searched(&mut self, unit: UnitKey<'_>, at: i64) -> Result<(), StorageError> {
        self.connection
            .execute(
                "INSERT OR REPLACE INTO auto_searches (kind, tmdb_id, season, episode, at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![unit.kind, unit.tmdb_id, unit.season, unit.episode, at],
            )
            .map(drop)
            .map_err(database("note an automatic search"))
    }

    /// The units that have been, or may have been, sent for automatically.
    pub fn auto_grabbed(&self) -> Result<Vec<AutoGrab>, StorageError> {
        self.connection
            .prepare("SELECT kind, tmdb_id, season, episode, at FROM auto_grabs")
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok(AutoGrab {
                            kind: row.get(0)?,
                            tmdb_id: row.get(1)?,
                            season: row.get(2)?,
                            episode: row.get(3)?,
                            at: row.get(4)?,
                        })
                    })?
                    .collect()
            })
            .map_err(database("read the automatic downloads"))
    }

    /// Takes a unit for one send, in one transaction with the count of recent ones. False
    /// where it was taken before, or `cap` have been taken since `after`.
    pub fn reserve(
        &mut self,
        unit: UnitKey<'_>,
        at: i64,
        after: i64,
        cap: u32,
    ) -> Result<bool, StorageError> {
        let failed = database("reserve an automatic download");
        let change = self.connection.transaction().map_err(&failed)?;
        let recent: u32 = change
            .query_row(
                "SELECT count(*) FROM auto_grabs WHERE at > ?1",
                [after],
                |row| row.get(0),
            )
            .map_err(&failed)?;
        if recent >= cap {
            return Ok(false);
        }
        let taken = change
            .execute(
                "INSERT OR IGNORE INTO auto_grabs (kind, tmdb_id, season, episode, at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![unit.kind, unit.tmdb_id, unit.season, unit.episode, at],
            )
            .map_err(&failed)?;
        change.commit().map_err(&failed)?;
        Ok(taken == 1)
    }

    /// Gives a unit back, only where it is certain that nothing was sent.
    pub fn release(&mut self, unit: UnitKey<'_>) -> Result<(), StorageError> {
        self.connection
            .execute(
                "DELETE FROM auto_grabs
                 WHERE kind = ?1 AND tmdb_id = ?2 AND season = ?3 AND episode = ?4",
                params![unit.kind, unit.tmdb_id, unit.season, unit.episode],
            )
            .map(drop)
            .map_err(database("release an automatic download"))
    }
}
