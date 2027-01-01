//! The operator's own Prowlarr (ADR-018): where it is, its key, and a search of it.
//! Nothing is downloaded or grabbed, and no link from a reply is kept.
//!
//! The address and key live in [`FILE`], which only its owner can read. The key goes to
//! that address and nowhere else: a new address has to come with its key.

use std::{
    fmt, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, Semaphore};
use zeroize::Zeroizing;

use crate::{
    outbound::{self, Client, Endpoint, encoded},
    storage,
    torznab::ParseError,
};

pub const FILE: &str = "prowlarr.json";
const TEMPORARY: &str = "prowlarr.json.tmp";
const MAX_FILE: u64 = 4096;
const MAX_URL: usize = 512;
const MAX_RELEASES: usize = 200;
const MAX_TITLE: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    NotSet,
    /// The address is not a usable URL, or its key could not be sent.
    Address,
    /// Another change to the connection is under way.
    Busy,
    NotStored,
    Outbound(outbound::Error),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    url: String,
    api_key: String,
}

struct Connected {
    url: String,
    endpoint: Endpoint,
}

/// A release, with nothing that could be followed or downloaded.
#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    pub title: String,
    pub indexer: String,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    pub age_days: Option<u32>,
}

#[derive(Deserialize)]
struct Listed {
    title: Option<String>,
    indexer: Option<String>,
    size: Option<i64>,
    seeders: Option<i64>,
    age: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    app_name: String,
    version: String,
}

type Current = Arc<Mutex<Option<Arc<Connected>>>>;

fn locked(current: &Current) -> MutexGuard<'_, Option<Arc<Connected>>> {
    current.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How far a change to the file got before it failed.
#[derive(Debug)]
enum Failed {
    /// The file is as it was.
    Unchanged(io::Error),
    /// It changed, but may not stay so through a power cut.
    Unsure(io::Error),
}

/// Lets a test stop a save where a caller could leave it.
#[cfg(test)]
type Pause = (
    tokio::sync::oneshot::Sender<()>,
    std::sync::mpsc::Receiver<()>,
);

pub struct Prowlarr {
    directory: PathBuf,
    client: OnceCell<Arc<Client>>,
    current: Current,
    /// Held by whatever is changing the file and `current`, to the end of the change.
    changing: Arc<Semaphore>,
    #[cfg(test)]
    test_endpoint: Option<fn(&str, Zeroizing<String>) -> Endpoint>,
    #[cfg(test)]
    pause: Mutex<Option<Pause>>,
}

impl fmt::Debug for Prowlarr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Prowlarr")
    }
}

impl Prowlarr {
    /// Reads the saved connection, if there is a usable one.
    pub fn new(directory: &Path) -> Self {
        let mut prowlarr = Self {
            directory: directory.to_owned(),
            client: OnceCell::new(),
            current: Current::default(),
            changing: Arc::new(Semaphore::new(1)),
            #[cfg(test)]
            test_endpoint: None,
            #[cfg(test)]
            pause: Mutex::default(),
        };
        match load(&directory.join(FILE)) {
            Ok(Some(stored)) => {
                let key = Zeroizing::new(stored.api_key);
                match prowlarr.endpoint(&stored.url, key) {
                    Ok(endpoint) => {
                        prowlarr.current = Arc::new(Mutex::new(Some(Arc::new(Connected {
                            url: stored.url,
                            endpoint,
                        }))));
                    }
                    Err(_) => tracing::warn!("{FILE} holds an unusable address or key"),
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "{FILE} was not read; connect Prowlarr again"),
        }
        prowlarr
    }

    fn endpoint(&self, url: &str, key: Zeroizing<String>) -> Result<Endpoint, Error> {
        #[cfg(test)]
        if let Some(make) = self.test_endpoint {
            return Ok(make(url, key));
        }
        if url.len() > MAX_URL {
            return Err(Error::Address);
        }
        Endpoint::prowlarr(url, key).map_err(|_| Error::Address)
    }

    fn current(&self) -> MutexGuard<'_, Option<Arc<Connected>>> {
        locked(&self.current)
    }

    /// The saved address. The key is never given out.
    pub fn url(&self) -> Option<String> {
        self.current().as_ref().map(|found| found.url.clone())
    }

    async fn client(&self) -> Result<Arc<Client>, Error> {
        // Reading the trusted certificates blocks.
        self.client
            .get_or_try_init(|| async {
                tokio::task::spawn_blocking(|| Arc::new(Client::patient()))
                    .await
                    .map_err(|_| Error::Outbound(outbound::Error::Protocol))
            })
            .await
            .cloned()
    }

    /// Asks Prowlarr for its status with this address and key, and saves them only if it
    /// answers. Returns its version.
    pub async fn connect(&self, url: &str, key: Zeroizing<String>) -> Result<String, Error> {
        let changing = Arc::clone(&self.changing)
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let url = url.trim().trim_end_matches('/').to_owned();
        let key = Zeroizing::new(key.trim().to_owned());
        if key.is_empty() {
            return Err(Error::Address);
        }
        let endpoint = self.endpoint(&url, key.clone())?;
        let status = self
            .client()
            .await?
            .json(&endpoint, "/api/v1/system/status".to_owned(), |body| {
                let status: Status =
                    serde_json::from_slice(body).map_err(|_| ParseError::Unexpected)?;
                if status.app_name != "Prowlarr" {
                    return Err(ParseError::Unexpected);
                }
                Ok(status.version)
            })
            .await
            .map_err(Error::Outbound)?;
        let stored = Stored {
            url: url.clone(),
            api_key: key.to_string(),
        };
        let version: String = status
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        let version = if endpoint.echoes_key(&version) {
            String::new()
        } else {
            version
        };
        let connected = Arc::new(Connected { url, endpoint });
        let (directory, current) = (self.directory.clone(), Arc::clone(&self.current));
        #[cfg(test)]
        let pause = self.pause.lock().unwrap().take();
        // Owns the permit and both halves of the change, so that a caller who leaves
        // cannot part them or let another change in between.
        tokio::task::spawn_blocking(move || {
            let _changing = changing;
            #[cfg(test)]
            if let Some((entered, release)) = pause {
                let _ = entered.send(());
                let _ = release.recv();
            }
            match save(&directory, stored) {
                Ok(()) => {
                    *locked(&current) = Some(connected);
                    tracing::info!("connected to Prowlarr");
                    Ok(())
                }
                Err(Failed::Unchanged(error)) => {
                    tracing::error!(%error, "the Prowlarr connection was not saved");
                    Err(Error::NotStored)
                }
                Err(Failed::Unsure(error)) => {
                    // Neither address is certainly the saved one, so neither is used.
                    *locked(&current) = None;
                    tracing::error!(%error, "connect Prowlarr again: it may not be saved");
                    Err(Error::NotStored)
                }
            }
        })
        .await
        .map_err(|_| Error::NotStored)??;
        Ok(version)
    }

    /// Removes the saved address and key. Like a save, it finishes even if nobody waits.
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
                    tracing::error!(%error, "the Prowlarr connection was not removed");
                    return Err(Error::NotStored);
                }
            }
            *locked(&current) = None;
            sync(&directory).map_err(|error| {
                tracing::error!(%error, "the removal may not be kept; disconnect again");
                Error::NotStored
            })
        })
        .await
        .map_err(|_| Error::NotStored)?
    }

    pub async fn search(&self, text: &str) -> Result<Vec<Release>, Error> {
        let connected = self.current().clone().ok_or(Error::NotSet)?;
        let target = format!(
            "/api/v1/search?type=search&limit=100&query={}",
            encoded(text)
        );
        let mut found = self
            .client()
            .await?
            .json(&connected.endpoint, target, releases)
            .await
            .map_err(Error::Outbound)?;
        found.retain(|release| {
            !connected.endpoint.echoes_key(&release.title)
                && !connected.endpoint.echoes_key(&release.indexer)
        });
        Ok(found)
    }
}

/// Text that is safe to show: no control characters, no longer than `most`.
fn shown(text: Option<String>, most: usize) -> String {
    let text = text.unwrap_or_default();
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect();
    // A link where a name belongs could carry a key.
    if clean.contains("://") || clean.starts_with("magnet:") {
        return String::new();
    }
    clean.trim().to_owned()
}

/// The best seeded first, of those that have a title.
fn releases(body: &[u8]) -> Result<Vec<Release>, ParseError> {
    let listed: Vec<Listed> = serde_json::from_slice(body).map_err(|_| ParseError::Unexpected)?;
    let mut found: Vec<Release> = listed
        .into_iter()
        .filter_map(|release| {
            let title = shown(release.title, MAX_TITLE);
            (!title.is_empty()).then(|| Release {
                title,
                indexer: shown(release.indexer, 100),
                size: release.size.and_then(|size| u64::try_from(size).ok()),
                seeders: release.seeders.and_then(|count| u32::try_from(count).ok()),
                age_days: release.age.and_then(|age| u32::try_from(age).ok()),
            })
        })
        .collect();
    found.sort_by_key(|release| std::cmp::Reverse(release.seeders));
    found.truncate(MAX_RELEASES);
    Ok(found)
}

/// Only a regular file of one name that no other user can read is believed.
fn load(path: &Path) -> io::Result<Option<Stored>> {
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
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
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
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| io::Error::other("it is not as Mediarr writes it"))
}

/// Replaces the file as a whole, private from the moment it exists.
fn save(directory: &Path, stored: Stored) -> Result<(), Failed> {
    let key = Zeroizing::new(stored.api_key);
    let mut text = Zeroizing::new(
        serde_json::to_vec(&Stored {
            url: stored.url,
            api_key: key.to_string(),
        })
        .map_err(|error| Failed::Unchanged(error.into()))?,
    );
    text.push(b'\n');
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

/// So that a new or removed name survives a power cut.
fn sync(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

#[cfg(test)]
#[path = "prowlarr_tests.rs"]
mod tests;
