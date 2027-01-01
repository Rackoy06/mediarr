//! The library's tables (ADR-021). Only rows go in and out; what they mean is in
//! [`crate::library`].

use rusqlite::params;

use super::{StorageError, Store, database};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleRow {
    pub kind: String,
    pub tmdb_id: u32,
    pub title: String,
    pub year: Option<u16>,
    pub poster: Option<String>,
    pub anime: bool,
    pub monitored: bool,
    /// Regular seasons when it was added; none for a film.
    pub seasons: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRow {
    pub kind: String,
    pub tmdb_id: u32,
    /// -1 for a film.
    pub season: i64,
    /// -1 for a whole season, or a film.
    pub episode: i64,
    /// The owner said so.
    pub have: bool,
    pub hash: Option<String>,
    pub client: Option<String>,
    /// qBittorrent was once seen to have finished it.
    pub completed: bool,
}

/// Which unit of which title.
#[derive(Debug, Clone, Copy)]
pub struct UnitKey<'a> {
    pub kind: &'a str,
    pub tmdb_id: u32,
    pub season: i64,
    pub episode: i64,
}

const ADD_UNIT: &str = "INSERT OR IGNORE INTO library_units (kind, tmdb_id, season, episode)
    VALUES (?1, ?2, ?3, ?4)";

impl Store {
    pub fn library_titles(&self) -> Result<Vec<TitleRow>, StorageError> {
        let failed = database("read the library");
        self.connection
            .prepare(
                "SELECT kind, tmdb_id, title, year, poster, anime, monitored, seasons
                 FROM library_titles ORDER BY added_at DESC, title",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok(TitleRow {
                            kind: row.get(0)?,
                            tmdb_id: row.get(1)?,
                            title: row.get(2)?,
                            year: row.get(3)?,
                            poster: row.get(4)?,
                            anime: row.get(5)?,
                            monitored: row.get(6)?,
                            seasons: row.get(7)?,
                        })
                    })?
                    .collect()
            })
            .map_err(failed)
    }

    pub fn library_units(&self) -> Result<Vec<UnitRow>, StorageError> {
        self.connection
            .prepare(
                "SELECT kind, tmdb_id, season, episode, have, hash, client, completed
                 FROM library_units ORDER BY kind, tmdb_id, season, episode",
            )
            .and_then(|mut statement| {
                statement
                    .query_map([], |row| {
                        Ok(UnitRow {
                            kind: row.get(0)?,
                            tmdb_id: row.get(1)?,
                            season: row.get(2)?,
                            episode: row.get(3)?,
                            have: row.get(4)?,
                            hash: row.get(5)?,
                            client: row.get(6)?,
                            completed: row.get(7)?,
                        })
                    })?
                    .collect()
            })
            .map_err(database("read the library"))
    }

    /// Adds a title, and for a film its one unit. One already there is left as it is.
    pub fn add_title(&mut self, title: &TitleRow) -> Result<(), StorageError> {
        let failed = database("add to the library");
        let change = self.connection.transaction().map_err(&failed)?;
        change
            .execute(
                "INSERT OR IGNORE INTO library_titles
                 (kind, tmdb_id, title, year, poster, anime, monitored, seasons, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                params![
                    title.kind,
                    title.tmdb_id,
                    title.title,
                    title.year,
                    title.poster,
                    title.anime,
                    title.monitored,
                    title.seasons
                ],
            )
            .map_err(&failed)?;
        if title.kind == "movie" {
            change
                .execute(ADD_UNIT, params![title.kind, title.tmdb_id, -1, -1])
                .map_err(&failed)?;
        }
        change.commit().map_err(&failed)
    }

    /// Forgets a title and what was noted of it. No file or torrent is touched.
    pub fn remove_title(&mut self, kind: &str, tmdb_id: u32) -> Result<(), StorageError> {
        let failed = database("remove from the library");
        let change = self.connection.transaction().map_err(&failed)?;
        // What was sent stays on record, so that it is not sent again.
        for sql in [
            "DELETE FROM auto_titles WHERE kind = ?1 AND tmdb_id = ?2",
            // What was sent stays linked, so that another release is not added beside it.
            "DELETE FROM library_units WHERE kind = ?1 AND tmdb_id = ?2 AND hash IS NULL",
            "DELETE FROM library_titles WHERE kind = ?1 AND tmdb_id = ?2",
        ] {
            change
                .execute(sql, params![kind, tmdb_id])
                .map_err(&failed)?;
        }
        change.commit().map_err(&failed)
    }

    pub fn set_monitored(
        &mut self,
        kind: &str,
        tmdb_id: u32,
        monitored: bool,
    ) -> Result<(), StorageError> {
        self.connection
            .execute(
                "UPDATE library_titles SET monitored = ?3 WHERE kind = ?1 AND tmdb_id = ?2",
                params![kind, tmdb_id, monitored],
            )
            .map(drop)
            .map_err(database("change the library"))
    }

    pub fn set_have(&mut self, unit: UnitKey<'_>, have: bool) -> Result<(), StorageError> {
        self.unit(
            unit,
            "UPDATE library_units SET have = ?5
             WHERE kind = ?1 AND tmdb_id = ?2 AND season = ?3 AND episode = ?4",
            &[&have],
        )
    }

    /// Notes which torrent is for a unit, or that none is.
    pub fn set_grab(
        &mut self,
        unit: UnitKey<'_>,
        grab: Option<(&str, &str)>,
    ) -> Result<(), StorageError> {
        let (hash, client) = grab.unzip();
        self.unit(
            unit,
            "UPDATE library_units SET hash = ?5, client = ?6, completed = 0
             WHERE kind = ?1 AND tmdb_id = ?2 AND season = ?3 AND episode = ?4",
            &[&hash, &client],
        )
    }

    /// Unlinks a unit, only where it is still linked to this torrent.
    pub fn clear_grab(&mut self, unit: UnitKey<'_>, hash: &str) -> Result<(), StorageError> {
        self.unit(
            unit,
            "UPDATE library_units SET hash = NULL, client = NULL, completed = 0
             WHERE kind = ?1 AND tmdb_id = ?2 AND season = ?3 AND episode = ?4 AND hash = ?5",
            &[&hash],
        )
    }

    pub fn set_completed(&mut self, unit: UnitKey<'_>) -> Result<(), StorageError> {
        self.unit(
            unit,
            "UPDATE library_units SET completed = 1
             WHERE kind = ?1 AND tmdb_id = ?2 AND season = ?3 AND episode = ?4",
            &[],
        )
    }

    /// Makes the unit if need be and changes it, in one transaction.
    fn unit(
        &mut self,
        unit: UnitKey<'_>,
        sql: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> Result<(), StorageError> {
        let failed = database("change the library");
        let change = self.connection.transaction().map_err(&failed)?;
        let mut all: Vec<&dyn rusqlite::ToSql> =
            vec![&unit.kind, &unit.tmdb_id, &unit.season, &unit.episode];
        change.execute(ADD_UNIT, all.as_slice()).map_err(&failed)?;
        all.extend_from_slice(values);
        change.execute(sql, all.as_slice()).map_err(&failed)?;
        change.commit().map_err(&failed)
    }
}
