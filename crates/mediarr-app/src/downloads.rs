//! Handing a release the administrator chose to qBittorrent (ADR-020).
//!
//! A search keeps each release's link here, under a random id that only the same session
//! can use, for a while. One explicit request sends one torrent once. What is about to be
//! sent is written down first. Where it then cannot be seen in qBittorrent, that note stays,
//! and the same torrent is only looked for, never sent again.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::{
    library::{Library, Target},
    prowlarr::{self, Link, Prowlarr},
    qbittorrent::{self, Added, QBittorrent, Settings, Sort},
    secretfile,
    signin::Token,
    torrent::{self, Hash, hex},
};

pub const FILE: &str = "downloads.json";
const TEMPORARY: &str = "downloads.json.tmp";
const MAX_FILE: u64 = 64 * 1024;
const MAX_RECORDS: usize = 200;
const MAX_OFFERS: usize = 1000;
const OFFERED_FOR: Duration = Duration::from_secs(30 * 60);
/// Looks for a torrent just sent, this many times, this far apart.
const LOOKS: u32 = 4;
const BETWEEN: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The release is no longer offered: search again.
    Gone,
    NotStored,
    /// qBittorrent answered that it would not take it.
    Rejected,
    /// Sent, but it is not listed: look in qBittorrent before trying again.
    Unknown,
    Prowlarr(prowlarr::Error),
    Torrent(torrent::Error),
    Client(qbittorrent::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Added,
    AlreadyThere,
}

struct Offer {
    id: String,
    session: Token,
    link: Link,
    /// What its indexer categories say it is.
    sort: Option<Sort>,
    /// The download client as it was when this was offered.
    client: Arc<Settings>,
    until: Instant,
}

/// What was sent where. `added` stays false where that was never seen.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Record {
    client: String,
    hash: String,
    added: bool,
}

impl Record {
    fn same(&self, other: &Self) -> bool {
        (&self.client, &self.hash) == (&other.client, &other.hash)
    }
}

pub struct Downloads {
    directory: PathBuf,
    pub client: QBittorrent,
    /// Where what a download is for is noted, where there is a database.
    library: Option<Arc<Library>>,
    prowlarr: Arc<Prowlarr>,
    offers: Mutex<VecDeque<Offer>>,
}

impl Downloads {
    pub fn new(directory: &Path, prowlarr: Arc<Prowlarr>, library: Option<Arc<Library>>) -> Self {
        Self {
            directory: directory.to_owned(),
            client: QBittorrent::new(directory),
            library,
            prowlarr,
            offers: Mutex::default(),
        }
    }

    fn offers(&self) -> MutexGuard<'_, VecDeque<Offer>> {
        self.offers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An id for a release that can be downloaded, where a download client is set up.
    pub fn offer(&self, session: Token, link: Link, sort: Option<Sort>) -> Option<String> {
        let client = self.client.current()?;
        let mut random = [0; 16];
        getrandom::fill(&mut random).ok()?;
        let id: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let now = Instant::now();
        let mut offers = self.offers();
        while offers
            .front()
            .is_some_and(|offer| offer.until <= now || offers.len() >= MAX_OFFERS)
        {
            offers.pop_front();
        }
        offers.push_back(Offer {
            id: id.clone(),
            session,
            link,
            sort,
            client,
            until: now + OFFERED_FOR,
        });
        Some(id)
    }

    fn offered(
        &self,
        session: &Token,
        id: &str,
    ) -> Result<(Link, Option<Sort>, Arc<Settings>), Error> {
        // Looked at while the connection is held, so it stays the one offered.
        let current = self.client.current().ok_or(Error::Gone)?;
        let offers = self.offers();
        let offer = offers
            .iter()
            .find(|offer| offer.id == id)
            .filter(|offer| {
                offer.session == *session
                    && offer.until > Instant::now()
                    && Arc::ptr_eq(&offer.client, &current)
            })
            .ok_or(Error::Gone)?;
        Ok((offer.link.clone(), offer.sort, current))
    }

    /// Sends an offered release. It runs to its end even if the caller leaves, so that
    /// what became of it is written down. Only one runs at a time, and none waits: a
    /// second is told to try again. The qBittorrent connection cannot change meanwhile.
    ///
    /// `sort` is what the reader was looking at; without it the indexer's word is taken.
    pub async fn grab(
        self: &Arc<Self>,
        session: Token,
        id: &str,
        sort: Option<Sort>,
        target: Option<Target>,
    ) -> Result<Outcome, Error> {
        let turn = self.client.hold().map_err(Error::Client)?;
        let (link, offered, client) = self.offered(&session, id)?;
        let sort = sort.or(offered);
        let downloads = Arc::clone(self);
        tokio::spawn(async move {
            let _turn = turn;
            downloads.send(link, sort, target, client).await
        })
        .await
        .map_err(|_| Error::Unknown)?
    }

    /// Notes in the library which torrent is for what, or that none is after all.
    async fn note(&self, target: Option<Target>, grab: Option<(&Hash, &str)>) -> Result<(), Error> {
        let (Some(library), Some(target)) = (&self.library, target) else {
            return Ok(());
        };
        let grab = grab.map(|(hash, client)| (hex(hash), client.to_owned()));
        library
            .with(move |store| {
                let grab = grab
                    .as_ref()
                    .map(|(hash, client)| (hash.as_str(), client.as_str()));
                store.set_grab(target.key(), grab)
            })
            .await
            .ok_or(Error::NotStored)
    }

    async fn send(
        &self,
        link: Link,
        sort: Option<Sort>,
        target: Option<Target>,
        client: Arc<Settings>,
    ) -> Result<Outcome, Error> {
        let category = client.categories.of(sort);
        let prepared = self.prowlarr.fetch(&link).await?;
        let session = self.client.session(&client).await.map_err(Error::Client)?;
        let there = || self.client.has(&client, &session, &prepared.hash);
        let record = |added| Record {
            client: client.url.clone(),
            hash: hex(&prepared.hash),
            added,
        };
        if there().await.map_err(Error::Client)? {
            self.write(record(true)).await?;
            self.note(target, Some((&prepared.hash, &client.url)))
                .await?;
            return Ok(Outcome::AlreadyThere);
        }
        // Sent before and never seen: it may yet appear, so it is not sent again.
        if self.unresolved(record(false)).await? {
            self.note(target, Some((&prepared.hash, &client.url)))
                .await?;
            return Err(Error::Unknown);
        }
        self.client
            .there(&client, &session, &[category])
            .await
            .map_err(Error::Client)?;
        // Nothing is sent that could not be written down.
        self.write(record(false)).await?;
        if let Err(problem) = self.note(target, Some((&prepared.hash, &client.url))).await {
            self.drop_note(record(false)).await?;
            return Err(problem);
        }
        let sent = match self
            .client
            .add(&client, &session, &prepared.payload, category)
            .await
        {
            Ok(sent) => sent,
            Err(problem) => {
                // Nothing left Mediarr, so nothing is outstanding.
                self.drop_note(record(false)).await?;
                self.note(target, None).await?;
                return Err(Error::Client(problem));
            }
        };
        // A reply alone is not believed: it must be listed.
        let mut listed = false;
        for look in 0..LOOKS {
            if look > 0 {
                tokio::time::sleep(BETWEEN).await;
            }
            listed = there().await.unwrap_or(false);
            if listed || sent == Added::No {
                break;
            }
        }
        match (listed, sent) {
            (true, _) => {
                // It is there whether or not this can be written.
                let _ = self.write(record(true)).await;
                Ok(Outcome::Added)
            }
            (false, Added::No) => {
                self.drop_note(record(false)).await?;
                self.note(target, None).await?;
                Err(Error::Rejected)
            }
            (false, _) => Err(Error::Unknown),
        }
    }

    /// Runs `edit` on the saved notes, off the async threads, saving where it says to.
    async fn notes<T: Send + 'static>(
        &self,
        edit: impl FnOnce(&mut Vec<Record>) -> Result<(bool, T), Error> + Send + 'static,
    ) -> Result<T, Error> {
        let directory = self.directory.clone();
        tokio::task::spawn_blocking(move || {
            let path = directory.join(FILE);
            let mut records: Vec<Record> = secretfile::load_up_to(&path, MAX_FILE)
                .map_err(|error| {
                    tracing::error!(%error, "{FILE} was left as it is; repair or move it");
                    Error::NotStored
                })?
                .unwrap_or_default();
            let (changed, answer) = edit(&mut records)?;
            if changed {
                secretfile::save(&directory, FILE, TEMPORARY, &records).map_err(|error| {
                    tracing::error!(?error, "the download was not written down");
                    Error::NotStored
                })?;
            }
            Ok(answer)
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

    async fn unresolved(&self, record: Record) -> Result<bool, Error> {
        self.notes(move |records| {
            let found = records.iter().any(|old| !old.added && old.same(&record));
            Ok((false, found))
        })
        .await
    }

    async fn drop_note(&self, record: Record) -> Result<(), Error> {
        self.notes(move |records| {
            records.retain(|old| !old.same(&record));
            Ok((true, ()))
        })
        .await
    }

    /// Replaces the note of this torrent at this client. Room is made from finished
    /// notes only: an unresolved one is never forgotten.
    async fn write(&self, record: Record) -> Result<(), Error> {
        self.notes(move |records| {
            records.retain(|old| !old.same(&record));
            while records.len() >= MAX_RECORDS {
                let Some(finished) = records.iter().position(|old| old.added) else {
                    tracing::error!("{FILE} is full of downloads that were never seen");
                    return Err(Error::NotStored);
                };
                records.remove(finished);
            }
            records.push(record);
            Ok((true, ()))
        })
        .await
    }
}

impl From<prowlarr::Fetch> for Error {
    fn from(problem: prowlarr::Fetch) -> Self {
        match problem {
            prowlarr::Fetch::Gone => Self::Gone,
            prowlarr::Fetch::Prowlarr(error) => Self::Prowlarr(error),
            prowlarr::Fetch::Torrent(error) => Self::Torrent(error),
        }
    }
}

#[cfg(test)]
#[path = "downloads_tests.rs"]
mod tests;
