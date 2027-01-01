//! The indexers the administrator added (ADR-018): keeping them and searching them.
//! Nothing is downloaded or grabbed, and no link from a reply is kept.
//!
//! They live in [`FILE`], which only its owner can read. A key goes to its own indexer's
//! address and nowhere else.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tokio::{
    sync::{OnceCell, OwnedSemaphorePermit, Semaphore},
    task::JoinSet,
    time::Instant,
};
use zeroize::Zeroizing;

use crate::{
    outbound::{self, Client, Endpoint},
    storage,
};

pub const FILE: &str = "indexers.json";
const TEMPORARY: &str = "indexers.json.tmp";
const MAX_FILE: u64 = 64 * 1024;
pub const MAX_INDEXERS: usize = 20;
const MAX_URL: usize = 512;
const MAX_NAME: usize = 40;
const MAX_RELEASES: usize = 200;
const AT_ONCE: usize = 4;
/// For all indexers together.
const SEARCH_TIME: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// No indexer is switched on.
    None,
    NotFound,
    /// The name, address or key cannot be used.
    Invalid,
    Full,
    /// A search, or a change to the list, is already under way.
    Busy,
    NotStored,
    /// [`FILE`] is there but cannot be used, so nothing may replace it.
    Unreadable,
    Outbound(outbound::Error),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    id: u32,
    name: String,
    url: String,
    api_key: Option<String>,
    enabled: bool,
}

struct Indexer {
    id: u32,
    name: String,
    url: String,
    key: Option<Zeroizing<String>>,
    enabled: bool,
    /// Kept across changes, so that a wait after a failure is too.
    endpoint: Arc<Endpoint>,
}

/// An indexer as it may be shown: never its key.
#[derive(Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: u32,
    pub name: String,
    pub url: String,
    pub enabled: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    pub title: String,
    pub indexer: String,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    pub age_days: Option<u32>,
}

#[derive(Debug, Default)]
pub struct Found {
    pub releases: Vec<Release>,
    /// The indexers that gave nothing, and why.
    pub failed: Vec<(String, outbound::Error)>,
}

type List = Arc<Mutex<Arc<Vec<Arc<Indexer>>>>>;

fn locked(list: &List) -> MutexGuard<'_, Arc<Vec<Arc<Indexer>>>> {
    list.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets a test stop a save where a caller could leave it.
#[cfg(test)]
type Pause = (
    tokio::sync::oneshot::Sender<()>,
    std::sync::mpsc::Receiver<()>,
);

pub struct Indexers {
    directory: PathBuf,
    client: OnceCell<Arc<Client>>,
    list: List,
    /// Held by whatever is changing the file and `list`, to the end of the change.
    changing: Arc<Semaphore>,
    searching: Semaphore,
    /// The file was left as found: nothing is listed and nothing is written.
    unreadable: bool,
    /// Test servers are on this computer, which is otherwise refused.
    #[cfg(test)]
    loopback: bool,
    #[cfg(test)]
    pause: Mutex<Option<Pause>>,
}

fn endpoint(
    url: &str,
    key: Option<&Zeroizing<String>>,
    #[cfg(test)] loopback: bool,
) -> Result<Arc<Endpoint>, Error> {
    if url.len() > MAX_URL {
        return Err(Error::Invalid);
    }
    #[cfg_attr(not(test), allow(unused_mut))]
    let mut endpoint = Endpoint::indexer(url, key.cloned()).map_err(|_| Error::Invalid)?;
    #[cfg(test)]
    if loopback {
        endpoint.allow_loopback();
    }
    Ok(Arc::new(endpoint))
}

fn named(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

impl Indexers {
    /// Reads the saved list. Anything wrong with the file leaves the whole of it alone.
    pub fn new(directory: &Path) -> Self {
        let (list, unreadable) = match read_list(&directory.join(FILE)) {
            Ok(list) => (list, false),
            Err(error) => {
                tracing::error!(
                    %error,
                    "{FILE} was left as it is; repair or move it, then restart Mediarr"
                );
                (Vec::new(), true)
            }
        };
        Self {
            directory: directory.to_owned(),
            client: OnceCell::new(),
            list: Arc::new(Mutex::new(Arc::new(list))),
            changing: Arc::new(Semaphore::new(1)),
            searching: Semaphore::new(1),
            unreadable,
            #[cfg(test)]
            loopback: false,
            #[cfg(test)]
            pause: Mutex::default(),
        }
    }

    /// An error where the saved list could not be read.
    pub fn readable(&self) -> Result<(), Error> {
        if self.unreadable {
            Err(Error::Unreadable)
        } else {
            Ok(())
        }
    }

    fn snapshot(&self) -> Arc<Vec<Arc<Indexer>>> {
        Arc::clone(&locked(&self.list))
    }

    pub fn list(&self) -> Vec<Listed> {
        self.snapshot()
            .iter()
            .map(|found| Listed {
                id: found.id,
                name: found.name.clone(),
                url: found.url.clone(),
                enabled: found.enabled,
            })
            .collect()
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

    fn turn(&self) -> Result<OwnedSemaphorePermit, Error> {
        self.readable()?;
        Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)
    }

    /// Saves `list` and then uses it. The task owns the turn and both halves, so that a
    /// caller who leaves cannot part them or let another change in between.
    async fn replace(
        &self,
        turn: OwnedSemaphorePermit,
        list: Vec<Arc<Indexer>>,
    ) -> Result<(), Error> {
        let (directory, current) = (self.directory.clone(), Arc::clone(&self.list));
        #[cfg(test)]
        let pause = self.pause.lock().unwrap().take();
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            #[cfg(test)]
            if let Some((entered, release)) = pause {
                let _ = entered.send(());
                let _ = release.recv();
            }
            match save(&directory, &list) {
                Ok(()) => {
                    *locked(&current) = Arc::new(list);
                    Ok(())
                }
                Err(Failed::Unchanged(error)) => {
                    tracing::error!(%error, "the indexers were not saved");
                    Err(Error::NotStored)
                }
                Err(Failed::Unsure(error)) => {
                    // The file holds the new list, which may not outlast a power cut.
                    *locked(&current) = Arc::new(list);
                    tracing::error!(%error, "the change to the indexers may not be kept");
                    Err(Error::NotStored)
                }
            }
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

    /// Asks the indexer what it offers, and adds it only if it answers.
    pub async fn add(
        &self,
        name: &str,
        url: &str,
        key: Option<Zeroizing<String>>,
    ) -> Result<(), Error> {
        let turn = self.turn()?;
        let name = named(name).ok_or(Error::Invalid)?;
        let url = url.trim().trim_end_matches('/').to_owned();
        let key = key
            .map(|key| Zeroizing::new(key.trim().to_owned()))
            .filter(|key| !key.is_empty());
        let endpoint = endpoint(
            &url,
            key.as_ref(),
            #[cfg(test)]
            self.loopback,
        )?;
        let mut list = self.snapshot().to_vec();
        if list.len() >= MAX_INDEXERS {
            return Err(Error::Full);
        }
        self.client()
            .await?
            .capabilities(&endpoint)
            .await
            .map_err(Error::Outbound)?;
        // The lowest number not in use; the list is short.
        let id = (1..=u32::MAX)
            .find(|id| list.iter().all(|found| found.id != *id))
            .ok_or(Error::Full)?;
        list.push(Arc::new(Indexer {
            id,
            name,
            url,
            key,
            enabled: true,
            endpoint,
        }));
        self.replace(turn, list).await
    }

    pub async fn set_enabled(&self, id: u32, enabled: bool) -> Result<(), Error> {
        let turn = self.turn()?;
        let mut list = self.snapshot().to_vec();
        let found = list
            .iter_mut()
            .find(|found| found.id == id)
            .ok_or(Error::NotFound)?;
        *found = Arc::new(Indexer {
            id,
            name: found.name.clone(),
            url: found.url.clone(),
            key: found.key.clone(),
            enabled,
            endpoint: Arc::clone(&found.endpoint),
        });
        self.replace(turn, list).await
    }

    pub async fn remove(&self, id: u32) -> Result<(), Error> {
        let turn = self.turn()?;
        let mut list = self.snapshot().to_vec();
        let before = list.len();
        list.retain(|found| found.id != id);
        if list.len() == before {
            return Err(Error::NotFound);
        }
        self.replace(turn, list).await
    }

    /// Asks an indexer that is switched on what it offers.
    pub async fn test(&self, id: u32) -> Result<(), Error> {
        let list = self.snapshot();
        let found = list
            .iter()
            .find(|found| found.id == id && found.enabled)
            .ok_or(Error::NotFound)?;
        self.client()
            .await?
            .capabilities(&found.endpoint)
            .await
            .map(|_| ())
            .map_err(Error::Outbound)
    }

    /// Asks every indexer that is switched on, a few at a time. One that fails does not
    /// hide what the others found.
    pub async fn search(&self, text: &str) -> Result<Found, Error> {
        self.readable()?;
        let _searching = self.searching.try_acquire().map_err(|_| Error::Busy)?;
        let asked: Vec<_> = self
            .snapshot()
            .iter()
            .filter(|found| found.enabled)
            .cloned()
            .collect();
        if asked.is_empty() {
            return Err(Error::None);
        }
        let client = self.client().await?;
        let deadline = Instant::now() + SEARCH_TIME;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_secs()).ok())
            .unwrap_or(0);
        let mut found = Found::default();
        let mut unanswered: Vec<Option<String>> = asked
            .iter()
            .map(|indexer| Some(indexer.name.clone()))
            .collect();
        let mut waiting = asked.into_iter().enumerate();
        // Dropping the set, as a caller who leaves does, ends the requests.
        let mut running = JoinSet::new();
        loop {
            while running.len() < AT_ONCE {
                let Some((place, indexer)) = waiting.next() else {
                    break;
                };
                let (client, text) = (Arc::clone(&client), text.to_owned());
                running.spawn(async move {
                    let reply = client.search(&indexer.endpoint, &text).await;
                    (place, indexer, reply)
                });
            }
            let Ok(Some(done)) = tokio::time::timeout_at(deadline, running.join_next()).await
            else {
                break;
            };
            let Ok((place, indexer, reply)) = done else {
                continue;
            };
            if let Some(name) = unanswered.get_mut(place) {
                *name = None;
            }
            match reply {
                Ok(results) => found
                    .releases
                    .extend(results.releases.into_iter().map(|release| {
                        Release {
                            title: release.title,
                            indexer: indexer.name.clone(),
                            size: release.size,
                            seeders: release.seeders,
                            age_days: release
                                .published
                                .and_then(|at| u32::try_from((now - at).max(0) / 86_400).ok()),
                        }
                    })),
                Err(error) => found.failed.push((indexer.name.clone(), error)),
            }
        }
        found.failed.extend(
            unanswered
                .into_iter()
                .flatten()
                .map(|name| (name, outbound::Error::Timeout)),
        );
        // The best seeded first, and then the newest.
        found.releases.sort_by_key(|release| {
            (
                std::cmp::Reverse(release.seeders),
                release.age_days.unwrap_or(u32::MAX),
            )
        });
        found.releases.truncate(MAX_RELEASES);
        Ok(found)
    }
}

/// Every saved indexer, or an error: a list with an entry left out would lose it at the
/// next change.
fn read_list(path: &Path) -> io::Result<Vec<Arc<Indexer>>> {
    let saved = load(path)?;
    let bad = |what| io::Error::other(what);
    if saved.len() > MAX_INDEXERS {
        return Err(bad("it lists too many indexers"));
    }
    let mut list: Vec<Arc<Indexer>> = Vec::with_capacity(saved.len());
    for saved in saved {
        if saved.id == 0 || list.iter().any(|found| found.id == saved.id) {
            return Err(bad("an indexer's number is zero or used twice"));
        }
        if named(&saved.name).as_deref() != Some(saved.name.as_str()) {
            return Err(bad("an indexer's name cannot be used"));
        }
        let key = saved.api_key.map(Zeroizing::new);
        let endpoint = endpoint(
            &saved.url,
            key.as_ref(),
            #[cfg(test)]
            true,
        )
        .map_err(|_| bad("an indexer's address or key cannot be used"))?;
        list.push(Arc::new(Indexer {
            id: saved.id,
            name: saved.name,
            url: saved.url,
            key,
            enabled: saved.enabled,
            endpoint,
        }));
    }
    Ok(list)
}

/// How far a change to the file got before it failed.
#[derive(Debug)]
enum Failed {
    /// The file is as it was.
    Unchanged(io::Error),
    /// It changed, but may not stay so through a power cut.
    Unsure(io::Error),
}

/// Only a regular file of one name that no other user can read is believed.
fn load(path: &Path) -> io::Result<Vec<Saved>> {
    let mut options = fs::File::options();
    options.read(true);
    // The open file is what is examined, and a link is not followed to it.
    #[cfg(target_os = "linux")]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let found = file.metadata()?;
    if !storage::is_unlinked_file(&found) || !storage::owner_only(&found) || found.len() > MAX_FILE
    {
        return Err(io::Error::other(
            "it is not a private file of the expected size",
        ));
    }
    let mut text = Zeroizing::new(String::new());
    file.take(MAX_FILE).read_to_string(&mut text)?;
    // The parser's own message could repeat the file.
    serde_json::from_str(&text).map_err(|_| io::Error::other("it is not as Mediarr writes it"))
}

/// Replaces the file as a whole, private from the moment it exists.
fn save(directory: &Path, list: &[Arc<Indexer>]) -> Result<(), Failed> {
    let saved: Vec<Saved> = list
        .iter()
        .map(|found| Saved {
            id: found.id,
            name: found.name.clone(),
            url: found.url.clone(),
            api_key: found.key.as_ref().map(|key| key.to_string()),
            enabled: found.enabled,
        })
        .collect();
    let text = serde_json::to_vec(&saved).map_err(|error| Failed::Unchanged(error.into()))?;
    let text = Zeroizing::new(text);
    let temporary = directory.join(TEMPORARY);
    // Left by an interrupted save. Removing a link removes the link only.
    match fs::remove_file(&temporary) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(Failed::Unchanged(error)),
    }
    let written = (|| {
        let mut file = storage::new_private_file(&temporary)?;
        if !storage::owner_only(&file.metadata()?) {
            return Err(io::Error::other("the folder would let other users read it"));
        }
        file.write_all(&text)?;
        file.sync_all()?;
        fs::rename(&temporary, directory.join(FILE))
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(Failed::Unchanged(error));
    }
    sync(directory).map_err(Failed::Unsure)
}

/// So that a new name survives a power cut.
fn sync(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

#[cfg(test)]
#[path = "indexers_tests.rs"]
mod tests;
